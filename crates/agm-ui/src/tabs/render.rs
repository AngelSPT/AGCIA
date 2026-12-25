//! Pintado de `WorkspaceView`: `Render`, cuerpo de pestaña y diálogo de confirmación.

use super::*;
use crate::action_icon::{button, glyph, Icon};

impl Render for WorkspaceView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.focus_rename_input(window, cx);
        if self.focus_pending {
            self.focus_pending = false;
            let sess = self.ws.tabs.get(self.ws.active).map(|t| t.session.clone());
            let want = std::mem::replace(&mut self.restore, Restore::Terminal);
            let mut done = false;
            if let Some(s) = &sess {
                match want {
                    Restore::Tree => {
                        if let Some(v) = self.trees.get(s) {
                            v.read(cx).focus_handle().focus(window, cx);
                            done = true;
                        }
                    }
                    Restore::Viewer => {
                        if let Some(v) = self.viewers.get(s) {
                            let fh = v.read(cx).focus_handle();
                            fh.focus(window, cx);
                            done = true;
                        }
                    }
                    Restore::Terminal => {}
                }
            }
            // El foco restaurado ya pertenece al árbol o al editor. En particular,
            // maximizar Markdown debe dejar el siguiente atajo en el documento.
            if !done {
                if let Some(pane) = self
                    .views
                    .get(self.ws.active)
                    .filter(|_| !self.special())
                    .and_then(|tp| tp.focused())
                {
                    pane.view.read(cx).focus_handle().focus(window, cx);
                } else {
                    self.focus.focus(window, cx);
                }
            }
        }
        // Story 67: con el manual abierto el foco de teclado va a su visor (flechas, RePág/AvPág, Alt+Z, Esc).
        if self.manual_active {
            if let Some(m) = self.manual.clone() {
                m.update(cx, |m, cx| m.ensure_focus(window, cx));
            }
        }
        // Story 140: con «Buscar» abierto el foco va a su campo de texto (al abrir, con el contenido seleccionado) o se mantiene dentro.
        if self.search_active {
            if let Some(s) = self.search.clone() {
                if std::mem::take(&mut self.search_focus_query) {
                    s.update(cx, |s, cx| s.focus_query(window, cx));
                } else {
                    s.update(cx, |s, cx| s.ensure_focus(window, cx));
                }
            }
        }
        // Story 94: las carpetas de `--open` se abren (en segundo plano) con la ventana ya presentada.
        if self.live && !self.start_open.is_empty() {
            for p in std::mem::take(&mut self.start_open) {
                self.open_folder(&p, window, cx);
            }
        }
        #[cfg(feature = "test-hooks")]
        if self.live {
            if let Some(sc) = self.script.take() {
                self.run_script(&sc, window, cx);
            }
        }
        self.ensure_tree(cx);
        self.check_git_project();
        self.check_remote_project(cx);
        self.check_android_project(cx);
        let active = self.ws.active;
        // QA 47 D1: los modales del árbol de una pestaña que no se ve (otra pestaña activa, Panel, árbol oculto) se cancelan.
        {
            let shown = (self.tree_visible && !self.special())
                .then(|| self.ws.tabs.get(active).map(|t| t.session.as_str()))
                .flatten();
            let open: Vec<String> = self
                .trees
                .iter()
                .filter(|(_, v)| v.read(cx).overlay_open())
                .map(|(k, _)| k.clone())
                .collect();
            let stale = stale_modal_sessions(shown, &open);
            if !stale.is_empty() {
                let views: Vec<Entity<TreeView>> = stale
                    .iter()
                    .filter_map(|k| self.trees.get(k).cloned())
                    .collect();
                cx.defer(move |cx| {
                    for v in views {
                        v.update(cx, |t, cx| t.dismiss_modals(cx));
                    }
                });
            }
        }
        // Story 52 (§10.1 3a): el diálogo del visor de una pestaña que no es la activa no se pinta ni recibe teclas, pero su
        // `ModalGuard` cierra el gate de toda la ventana: se cancela (equivale a «Cancelar»; el texto editado se conserva).
        {
            let shown = self.ws.tabs.get(active).map(|t| t.session.as_str());
            let open: Vec<String> = self
                .viewers
                .iter()
                .filter(|(_, v)| v.read(cx).has_dialog())
                .map(|(k, _)| k.clone())
                .collect();
            let stale = stale_modal_sessions(shown, &open);
            if !stale.is_empty() {
                let views: Vec<Entity<CodeView>> = stale
                    .iter()
                    .filter_map(|k| self.viewers.get(k).cloned())
                    .collect();
                cx.defer(move |cx| {
                    for v in views {
                        v.update(cx, |v, cx| {
                            v.dismiss_dialog(cx);
                        });
                    }
                });
            }
        }
        if self.shown_active != Some(active) && !self.ws.tabs.is_empty() {
            self.shown_active = Some(active);
            self.scroll_retry = 4;
        }
        // En las primeras pasadas la barra aún no tiene medidas (al restaurar muchas pestañas el desplazamiento
        // se perdía): se reclama la pestaña activa unos fotogramas seguidos.
        if self.scroll_retry > 0 && !self.ws.tabs.is_empty() {
            self.scroll_retry -= 1;
            self.bar_scroll.scroll_to_item(active);
            cx.notify();
        }
        let t = cx.theme();
        let (c, px_) = (th::color, px);
        // Las pestañas se desplazan dentro de su propio contenedor; el `+` y el aviso quedan siempre visibles.
        let mut tabs_bar = div()
            .id("barra")
            .overflow_x_scroll()
            .track_scroll(&self.bar_scroll)
            .flex()
            .flex_row()
            .items_end()
            .flex_1()
            .min_w_0()
            .h_full()
            .gap(px_(t.space.s1));
        let attn = self.snapshot.as_ref().map_or(0, panel_view::attention);
        let panel_on = self.panel_active && !self.overlay_view();
        let monitor_on = panel_on && self.monitor.is_some();
        let usage_on = self.usage_active && !self.manual_active;
        let manual_on = self.manual_active;
        let settings_on = self.settings_active;
        let search_on = self.search_active;
        let shown_opening = self.opening_shown();
        let body_key = if search_on && self.search.is_some() {
            BodyKey::Search
        } else if settings_on && self.settings.is_some() {
            BodyKey::Settings
        } else if manual_on && self.manual.is_some() {
            BodyKey::Manual
        } else if usage_on && self.usage.is_some() {
            BodyKey::Usage
        } else if panel_on {
            BodyKey::Panel
        } else if let Some(opening) = shown_opening.and_then(|gen| self.openings.get(gen)) {
            BodyKey::Opening(opening.gen)
        } else if let Some(t) = self.ws.tabs.get(active) {
            BodyKey::Tab(t.session.clone())
        } else {
            BodyKey::Empty
        };
        let body_changed = body_key != self.last_body_key;
        if body_changed {
            if !self.view_motion.active(std::time::Instant::now()) {
                self.view_motion = crate::motion::entrance_motion(t);
            }
            self.focus_motion = crate::motion::Selection::new();
        }
        self.tab_motion.update(Some(&body_key), t, window);
        self.last_body_key = body_key;
        let view_v = crate::motion::step(&mut self.view_motion, window);
        let panel_tab = {
            let el = div()
                .id("tab-panel")
                .flex_none()
                .flex()
                .flex_row()
                .items_center()
                .gap(px_(t.space.s2))
                .h(px_(t.heights.tab))
                .px(px_(t.space.s3))
                .rounded_t(px_(t.radii.sm))
                .cursor_pointer()
                .text_color(c(if panel_on {
                    t.fg.primary
                } else {
                    t.fg.secondary
                }))
                .font_weight(th::weight(if panel_on {
                    t.text.md.weight
                } else {
                    t.text.base.weight
                }));
            let level = self.tab_motion.level(|key| *key == BodyKey::Panel);
            let el = tab_selection(el, level, panel_on, t);
            el.on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| this.show_panel(cx)))
                .child(glyph(Icon::Panel))
                .child("Panel")
                .when(attn > 0, |d| {
                    d.child(
                        th::text(div(), t.text.xs)
                            .px(px_(t.space.s2))
                            .rounded(px_(t.radii.sm))
                            .bg(c(t.status.waiting.tint))
                            .text_color(c(t.status.waiting.fg))
                            .child(attn.to_string()),
                    )
                })
        };
        // Story 64: mientras la vista de uso está abierta aparece su pestaña junto a «Panel» (×/Esc la cierran).
        let usage_tab = usage_on.then(|| {
            th::text(div(), t.text.base)
                .id("tab-uso")
                .flex_none()
                .flex()
                .flex_row()
                .items_center()
                .gap(px_(t.space.s2))
                .h(px_(t.heights.tab))
                .pl(px_(t.space.s3))
                .pr(px_(t.space.s2))
                .rounded_t(px_(t.radii.sm))
                .bg(c(t.bg.raised))
                .border_b(px_(t.borders.marker))
                .border_color(c(t.accent.base))
                .text_color(c(t.fg.primary))
                .font_weight(th::weight(t.text.md.weight))
                .child(glyph(Icon::Chart))
                .child("Uso de IA")
                .child(
                    button("uso-cerrar", Icon::Close, "Cerrar Uso de IA", t).on_click(
                        cx.listener(|this, _e: &ClickEvent, _w, cx| this.close_usage(cx)),
                    ),
                )
        });
        // Story 67: mientras el manual está abierto aparece su pestaña junto a «Panel» (×/Esc la cierran).
        let manual_tab = manual_on.then(|| {
            th::text(div(), t.text.base)
                .id("tab-manual")
                .flex_none()
                .flex()
                .flex_row()
                .items_center()
                .gap(px_(t.space.s2))
                .h(px_(t.heights.tab))
                .pl(px_(t.space.s3))
                .pr(px_(t.space.s2))
                .rounded_t(px_(t.radii.sm))
                .bg(c(t.bg.raised))
                .border_b(px_(t.borders.marker))
                .border_color(c(t.accent.base))
                .text_color(c(t.fg.primary))
                .font_weight(th::weight(t.text.md.weight))
                .child(glyph(Icon::Book))
                .child(manual_view::TITLE)
                .child(
                    button("manual-cerrar", Icon::Close, "Cerrar manual", t).on_click(
                        cx.listener(|this, _e: &ClickEvent, _w, cx| this.close_manual(true, cx)),
                    ),
                )
        });
        // Story 104: mientras «Ajustes» está abierto aparece su pestaña (×/Esc la cierran).
        let settings_tab = settings_on.then(|| {
            th::text(div(), t.text.base)
                .id("tab-ajustes")
                .flex_none()
                .flex()
                .flex_row()
                .items_center()
                .gap(px_(t.space.s2))
                .h(px_(t.heights.tab))
                .pl(px_(t.space.s3))
                .pr(px_(t.space.s2))
                .rounded_t(px_(t.radii.sm))
                .bg(c(t.bg.raised))
                .border_b(px_(t.borders.marker))
                .border_color(c(t.accent.base))
                .text_color(c(t.fg.primary))
                .font_weight(th::weight(t.text.md.weight))
                .child(glyph(Icon::Settings))
                .child(agm_core::file_menu::SETTINGS)
                .child(
                    button("ajustes-cerrar", Icon::Close, "Cerrar ajustes", t).on_click(
                        cx.listener(|this, _e: &ClickEvent, _w, cx| this.close_settings(true, cx)),
                    ),
                )
        });
        // Story 140: mientras «Buscar» está abierto aparece su pestaña (×/Esc la cierran).
        let search_tab = search_on.then(|| {
            th::text(div(), t.text.base)
                .id("tab-buscar")
                .flex_none()
                .flex()
                .flex_row()
                .items_center()
                .gap(px_(t.space.s2))
                .h(px_(t.heights.tab))
                .pl(px_(t.space.s3))
                .pr(px_(t.space.s2))
                .rounded_t(px_(t.radii.sm))
                .bg(c(t.bg.raised))
                .border_b(px_(t.borders.marker))
                .border_color(c(t.accent.base))
                .text_color(c(t.fg.primary))
                .font_weight(th::weight(t.text.md.weight))
                .child(glyph(Icon::Search))
                .child(crate::search_view::TITLE)
                .child(
                    button("buscar-cerrar", Icon::Close, "Cerrar búsqueda", t).on_click(
                        cx.listener(|this, _e: &ClickEvent, _w, cx| {
                            this.close_search(true, true, cx)
                        }),
                    ),
                )
        });
        tabs_bar = tabs_bar
            .child(panel_tab)
            .children(usage_tab)
            .children(manual_tab)
            .children(settings_tab)
            .children(search_tab)
            .child(
                div()
                    .flex_none()
                    .w(px_(t.borders.hairline))
                    .h(px_(t.space.s4))
                    .mx(px_(t.space.s2))
                    .mb(px_(t.space.s2))
                    .bg(c(t.border.default)),
            );
        let menu_open = self.tab_menu.is_some();
        for (i, tab) in self.ws.tabs.iter().enumerate() {
            let label = title(tab);
            let editing_tab = self.rename.as_ref().and_then(|r| match &r.target {
                rename::RenameTarget::Tab(s) if *s == tab.session => Some(r.input.clone()),
                _ => None,
            });
            let tab_color = tab
                .color
                .and_then(|k| t.tab_colors.get(usize::from(k)).copied());
            let on = i == active
                && !panel_on
                && !usage_on
                && !manual_on
                && !settings_on
                && !search_on
                && shown_opening.is_none();
            let pstate = self
                .snapshot
                .as_ref()
                .and_then(|sn| sn.projects.iter().find(|p| p.id == tab.session))
                .and_then(|p| p.state);
            let mut tip = format!("{}  ·  {}", tab.origin_or_cwd(), tab.session);
            if let Some(st) = pstate {
                tip.push_str(&format!("  ·  {}", st.label()));
            }
            if let Some(a) = self
                .trees
                .get(&tab.session)
                .and_then(|t| t.read(cx).agf().cloned())
            {
                tip.push_str(&format!("  ·  {}", a.label()));
            }
            let group: SharedString = format!("tab-{i}").into();
            let el = div()
                .id(("tab", i))
                .group(group.clone())
                .flex_none()
                .flex()
                .flex_row()
                .items_center()
                .gap(px_(t.space.s2))
                .h(px_(t.heights.tab))
                .min_w(px_(t.widths.tab_min))
                .max_w(px_(t.widths.tab_max))
                .pl(px_(t.space.s3))
                .pr(px_(t.space.s2))
                .rounded_t(px_(t.radii.sm))
                .cursor_pointer()
                .text_color(c(if on { t.fg.primary } else { t.fg.secondary }))
                .font_weight(th::weight(if on {
                    t.text.md.weight
                } else {
                    t.text.base.weight
                }));
            let level = self
                .tab_motion
                .level(|key| matches!(key, BodyKey::Tab(session) if *session == tab.session));
            let el = tab_selection(el, level, on, t);
            // Story 115 (FR-91): color de la pestaña = filete superior (token `tab_colors`, >= 3:1 en los 3 temas), un hijo
            // absoluto: el borde de GPUI es de un solo color y el inferior de la activa ya es el acento.
            let stripe = tab_color.map(|col| {
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(px_(t.borders.marker))
                    .rounded_t(px_(t.radii.sm))
                    .bg(c(col))
            });
            let el = el.relative().children(stripe);
            tabs_bar = tabs_bar.child(
                el.when(!menu_open, |d| {
                    d.tooltip(move |_w, cx| cx.new(|_| DragGhost(tip.clone())).into())
                })
                .on_click(cx.listener(move |this, e: &ClickEvent, w, cx| {
                    this.activate(i, cx);
                    // Story 115: doble clic = renombrar en la propia pestaña (sin temporizadores).
                    if e.click_count() >= 2 {
                        this.start_rename_tab(i, w, cx);
                    }
                }))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, e: &MouseDownEvent, w, cx| {
                        this.open_tab_menu(i, e.position, w, cx);
                        cx.stop_propagation();
                    }),
                )
                .on_drag(DragTab(i, label.clone()), |d, _pos, _w, cx| {
                    cx.new(|_| DragGhost(d.1.clone()))
                })
                .drag_over::<DragTab>(move |s, _, _, _| s.bg(c(t.bg.overlay)))
                .on_drop(cx.listener(move |this, d: &DragTab, _w, cx| this.move_tab(d.0, i, cx)))
                .when_some(pstate, |d, st| {
                    d.child(
                        th::text(div(), t.text.sm)
                            .flex_none()
                            .text_color(c(panel_view::state_colors(t, st).0))
                            .child(st.glyph()),
                    )
                })
                .child(match editing_tab {
                    Some(input) => div().flex_1().min_w_0().h_full().child(input),
                    None => div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(label),
                })
                .child({
                    // «×»: visible en la activa y al pasar por la pestaña; `muted` -> `primary` al pasar por encima.
                    let x = button(("close", i), Icon::Close, "Cerrar pestaña", t).on_click(
                        cx.listener(move |this, _e: &ClickEvent, _w, cx| {
                            cx.stop_propagation();
                            this.request_close(i, cx)
                        }),
                    );
                    if on {
                        x
                    } else {
                        x.invisible().group_hover(group, |s| s.visible())
                    }
                }),
            );
        }
        // Story 94: aperturas en curso («abriendo…») o fallidas, tras las pestañas reales; cada una con su «×».
        for o in self.openings.iter() {
            let (gen, on) = (o.gen, shown_opening == Some(o.gen));
            let failed = matches!(o.state, OpenState::Failed(_));
            let label = agm_core::opening::label(&o.path);
            let tip = match &o.state {
                OpenState::Probing => format!("{}  ·  abriendo…", o.path),
                OpenState::Failed(e) => format!("{}  ·  {e}", o.path),
            };
            let el = div()
                .id(("abriendo", gen as usize))
                .flex_none()
                .flex()
                .flex_row()
                .items_center()
                .gap(px_(t.space.s2))
                .h(px_(t.heights.tab))
                .min_w(px_(t.widths.tab_min))
                .max_w(px_(t.widths.tab_max))
                .pl(px_(t.space.s3))
                .pr(px_(t.space.s2))
                .rounded_t(px_(t.radii.sm))
                .cursor_pointer()
                .text_color(c(if failed {
                    t.status.warn.fg
                } else if on {
                    t.fg.primary
                } else {
                    t.fg.secondary
                }))
                .font_weight(th::weight(if on {
                    t.text.md.weight
                } else {
                    t.text.base.weight
                }));
            let level = self.tab_motion.level(|key| *key == BodyKey::Opening(gen));
            let el = tab_selection(el, level, on, t);
            tabs_bar =
                tabs_bar.child(
                    el.tooltip(move |_w, cx| cx.new(|_| DragGhost(tip.clone())).into())
                        .on_click(cx.listener(move |this, _e: &ClickEvent, _w, cx| {
                            this.show_opening(gen, cx)
                        }))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(format!(
                                    "{label} · {}",
                                    if failed { "error" } else { "abriendo…" }
                                )),
                        )
                        .child(
                            button(
                                ("abriendo-cerrar", gen as usize),
                                Icon::Close,
                                "Cancelar apertura",
                                t,
                            )
                            .on_click(cx.listener(
                                move |this, _e: &ClickEvent, _w, cx| {
                                    cx.stop_propagation();
                                    this.close_opening(gen, cx)
                                },
                            )),
                        ),
                );
        }
        let mut bar = th::text(div(), t.text.base)
            .flex()
            .flex_row()
            .items_end()
            .h(px_(t.heights.tab_bar))
            .w_full()
            .flex_none()
            .px(px_(t.space.s2))
            .bg(c(t.bg.base))
            .border_b(px_(t.borders.hairline))
            .border_color(c(t.border.subtle))
            .child(tabs_bar)
            .child(
                button("nueva", Icon::Plus, "Abrir carpeta", t)
                    .size(px_(t.heights.tab))
                    .on_click(
                        cx.listener(|this, _e: &ClickEvent, w, cx| this.pick_folder(false, w, cx)),
                    ),
            );
        if let Some(n) = &self.notice {
            bar = bar.child(
                th::text(div(), t.text.sm)
                    .flex_none()
                    .h(px_(t.heights.tab))
                    .flex()
                    .items_center()
                    .ml(px_(t.space.s3))
                    .text_color(c(t.status.warn.fg))
                    .child(n.clone()),
            );
        }
        let helper_banner = self.render_helper_banner(cx);
        let panel_body = panel_on.then(|| {
            if monitor_on {
                return self.render_monitor(window, cx);
            }
            let data = self.panel_data(cx);
            let go = cx.listener(|this, t: &(String, Option<String>), _w, cx| {
                this.focus_session(&t.0, t.1.as_deref(), cx)
            });
            let go: panel_view::Go = std::rc::Rc::new(move |p, s, w, app| {
                go(&(p.to_string(), s.map(str::to_string)), w, app)
            });
            let dec = cx.listener(
                |this, t: &(String, u64, agm_core::panel_driver::Decision), _w, _cx| {
                    this.decide_pending(&t.0, t.1, t.2)
                },
            );
            let decide: panel_view::Decide = std::rc::Rc::new(move |sid, seq, d, w, app| {
                dec(&(sid.to_string(), seq, d), w, app)
            });
            let open = cx.listener(|this, cwd: &String, w, cx| this.open_external(cwd, w, cx));
            let open: panel_view::ExtAct =
                std::rc::Rc::new(move |cwd, w, app| open(&cwd.to_string(), w, app));
            let dis = cx.listener(|this, sid: &String, _w, _cx| this.dismiss_external(sid));
            let dismiss: panel_view::ExtAct =
                std::rc::Rc::new(move |sid, w, app| dis(&sid.to_string(), w, app));
            let hl = cx.listener(|this, p: &String, w, cx| this.open_history_of(p, w, cx));
            let hist: panel_view::ExtAct =
                std::rc::Rc::new(move |p, w, app| hl(&p.to_string(), w, app));
            let again = cx.listener(|this, _: &(), _w, cx| {
                if let Some(d) = &this.panel_driver {
                    d.recheck_hooks();
                    d.refresh();
                }
                this.refresh_project_info();
                this.refresh_panel_fg(cx);
            });
            let again: crate::empty_state::Action =
                std::rc::Rc::new(move |w, app| again(&(), w, app));
            let chk = cx.listener(|this, sid: &String, _w, cx| this.toggle_panel_check(sid, cx));
            let toggle_check: panel_view::ExtAct =
                std::rc::Rc::new(move |sid, w, app| chk(&sid.to_string(), w, app));
            let send = cx.listener(|this, _: &(), w, cx| this.open_send_to(w, cx));
            let open_send: crate::empty_state::Action =
                std::rc::Rc::new(move |w, app| send(&(), w, app));
            let qed = cx.listener(|this, sid: &String, w, cx| this.open_queue_editor(sid, w, cx));
            let open_queue: panel_view::ExtAct =
                std::rc::Rc::new(move |sid, w, app| qed(&sid.to_string(), w, app));
            let ih = cx.listener(|this, _: &(), _w, cx| this.run_install_hooks(cx));
            let install_hooks: crate::empty_state::Action =
                std::rc::Rc::new(move |w, app| ih(&(), w, app));
            let q_actions = panel_view::QueueActions {
                toggle_check,
                open_send,
                open_queue,
                install_hooks,
            };
            panel_view::render(
                &data, go, decide, open, dismiss, hist, again, q_actions, window, cx,
            )
        });
        // Story 64: la vista de uso ocupa el área principal con prioridad sobre el Panel y los proyectos.
        let usage_body = self
            .usage
            .clone()
            .filter(|_| self.usage_active && !self.manual_active);
        // Story 67: el manual tiene prioridad sobre todo lo demás.
        let manual_body = self.manual.clone().filter(|_| self.manual_active);
        // Story 104: «Ajustes» (una sola vista especial a la vez: abrir otra lo cierra).
        let settings_body = self.settings.clone().filter(|_| self.settings_active);
        // Story 140: «Buscar».
        let search_body = self.search.clone().filter(|_| self.search_active);
        // Story 94: la pestaña «abriendo…»/con error ocupa el área principal (estado vacío con «Reintentar/Cerrar»).
        let opening_body = shown_opening
            .and_then(|g| self.openings.get(g).cloned())
            .filter(|_| {
                panel_body.is_none()
                    && usage_body.is_none()
                    && manual_body.is_none()
                    && settings_body.is_none()
                    && search_body.is_none()
            });
        let body = match self.views.get(active).filter(|_| {
            panel_body.is_none()
                && usage_body.is_none()
                && manual_body.is_none()
                && settings_body.is_none()
                && search_body.is_none()
                && opening_body.is_none()
        }) {
            Some(tp) => {
                let viewer = self
                    .ws
                    .tabs
                    .get(active)
                    .and_then(|t| self.viewers.get(&t.session))
                    .cloned();
                let tree = if self.tree_visible {
                    self.ws
                        .tabs
                        .get(active)
                        .and_then(|t| self.trees.get(&t.session))
                        .cloned()
                } else {
                    None
                };
                let pstate = self.pane_state(active);
                let agg = self.tab_state(active);
                let editing = self.rename.as_ref().and_then(|r| match &r.target {
                    rename::RenameTarget::Pane(s, id)
                        if self.ws.tabs.get(active).is_some_and(|t| t.session == *s) =>
                    {
                        Some((*id, r.input.clone()))
                    }
                    _ => None,
                });
                let tree_focus = tree.as_ref().map(|tree| tree.read(cx).focus_handle());
                watch_tree_focus(&mut self.tree_focus_watch, tree_focus.as_ref(), window, cx);
                let focus = if tree_focus
                    .as_ref()
                    .is_some_and(|handle| handle.contains_focused(window, cx))
                {
                    BodyFocus::Tree
                } else {
                    BodyFocus::Pane(tp.layout.focus())
                };
                self.focus_motion.update(Some(&focus), t, window);
                let panes_el = panes::render_panes(
                    tp,
                    self.sep_drag.as_deref(),
                    pstate,
                    agg,
                    editing,
                    &self.focus_motion,
                    cx,
                );
                self.render_body_row(tree, viewer, panes_el, window, cx)
            }
            None => {
                self.tree_focus_watch = None;
                if let Some(s) = search_body {
                    div().flex_1().min_h_0().w_full().child(s)
                } else if let Some(s) = settings_body {
                    div().flex_1().min_h_0().w_full().child(s)
                } else if let Some(m) = manual_body {
                    div().flex_1().min_h_0().w_full().flex().child(m)
                } else if let Some(u) = usage_body {
                    div().flex_1().min_h_0().w_full().child(u)
                } else if let Some(p) = panel_body {
                    div().flex_1().min_h_0().w_full().child(p)
                } else if let Some(o) = opening_body {
                    let gen = o.gen;
                    let retry = cx.listener(move |this, _: &(), w, cx| this.retry_open(gen, w, cx));
                    let retry: crate::empty_state::Action =
                        std::rc::Rc::new(move |w, app| retry(&(), w, app));
                    let close =
                        cx.listener(move |this, _: &(), _w, cx| this.close_opening(gen, cx));
                    let close: crate::empty_state::Action =
                        std::rc::Rc::new(move |w, app| close(&(), w, app));
                    let err = match &o.state {
                        OpenState::Failed(e) => Some(e.as_str()),
                        OpenState::Probing => None,
                    };
                    div()
                        .flex_1()
                        .w_full()
                        .child(crate::empty_state::render_opening(
                            &o.path,
                            err,
                            &format!("abriendo-{gen}"),
                            retry,
                            close,
                            window,
                            cx,
                        ))
                } else {
                    // Story 24: sin proyectos -> estado vacío con la acción «Abrir carpeta…».
                    let open = cx.listener(|this, _: &(), w, cx| this.pick_folder(true, w, cx));
                    let action: crate::empty_state::Action =
                        std::rc::Rc::new(move |w, app| open(&(), w, app));
                    div().flex_1().w_full().child(crate::empty_state::render(
                        &crate::empty_state::Empty::NoProjects,
                        "sin-proyectos",
                        Some(action),
                        window,
                        cx,
                    ))
                }
            }
        };
        let body = body.relative().when(view_v < 1.0, |d| {
            d.child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left_0()
                    .right_0()
                    .bg(c(t.bg.base).opacity(0.16 * (1.0 - view_v))),
            )
        });
        // Barra de estado (UX §5, maqueta `Workspace`): ruta del proyecto (mono), rama y recuentos de git, fase/feature de
        // `agf` y, a la derecha, el nº de sesiones; ninguna sin pestañas.
        let summary = self
            .snapshot
            .as_ref()
            .map(panel_view::summary_counts)
            .filter(|v| !v.is_empty());
        // Color semántico legible sobre la barra (4,5:1); si no llega (azul de VS Code) se pasa a `status_bar.fg` (S300).
        let on_bar = |t: &'static agm_theme::Theme, col: u32| {
            if agm_theme::contrast(col, t.status_bar.bg) >= 4.5 {
                col
            } else {
                t.status_bar.fg
            }
        };
        let summary_el = |t: &'static agm_theme::Theme, v: Vec<(SessionState, usize)>| {
            let n = v.len();
            div()
                .flex_none()
                .ml(px_(t.space.s4))
                .flex()
                .flex_row()
                .gap(px_(t.space.s2))
                .children(v.into_iter().enumerate().map(|(i, (st, k))| {
                    div()
                        .flex()
                        .flex_row()
                        .gap(px_(t.space.s2))
                        .child(
                            div()
                                .text_color(c(on_bar(t, panel_view::state_colors(t, st).0)))
                                .child(format!("{} {}", st.glyph(), st.count_label(k))),
                        )
                        .when(i + 1 < n, |d| {
                            d.child(div().text_color(c(t.status_bar.fg_muted)).child("·"))
                        })
                }))
        };
        let status = self
            .ws
            .tabs
            .get(active)
            .filter(|_| !self.special())
            .map(|tab| {
                let n = self
                    .views
                    .get(active)
                    .map(|tp| tp.layout.len())
                    .unwrap_or(1);
                let tree = self.trees.get(&tab.session).map(|t| t.read(cx));
                let mono = crate::fonts::terminal_family();
                let git = tree.and_then(|tv| tv.git().map(|g| (g.clone(), tv.git_counts())));
                let agf = tree.and_then(|tv| tv.agf().cloned());
                let git_el = git.map(|(g, cn)| match g {
                    GitState::Repo(i) => {
                        let mut det: Vec<String> = Vec::new();
                        for (l, v) in [
                            ("M", cn.modified),
                            ("A", cn.added),
                            ("?", cn.untracked),
                            ("!", cn.conflicted),
                        ] {
                            if v > 0 {
                                det.push(format!("{l} {v}"));
                            }
                        }
                        if i.ahead > 0 {
                            det.push(format!("↑{}", i.ahead));
                        }
                        if i.behind > 0 {
                            det.push(format!("↓{}", i.behind));
                        }
                        let det = if det.is_empty() {
                            "sin cambios".to_string()
                        } else {
                            det.join(" · ")
                        };
                        div()
                            .id("barra-git")
                            .flex_none()
                            .flex()
                            .flex_row()
                            .gap(px_(t.space.s2))
                            .child(
                                div()
                                    .font_family(mono)
                                    .text_color(c(t.status_bar.fg))
                                    .child(i.branch.clone()),
                            )
                            .child(div().text_color(c(t.status_bar.fg_muted)).child(det))
                    }
                    _ => div()
                        .id("barra-git")
                        .flex_none()
                        .text_color(c(t.status_bar.fg_muted))
                        .child("git n/d"),
                });
                let agf_el = agf.map(|a| {
                    div()
                        .id("barra-agf")
                        .flex()
                        .flex_row()
                        .min_w_0()
                        .gap(px_(t.space.s2))
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_color(c(t.status_bar.fg))
                                .child(a.label()),
                        )
                        .when_some(a.progress(), |d, p| {
                            d.child(
                                div()
                                    .flex_none()
                                    .text_color(c(t.status_bar.fg_muted))
                                    .child(p),
                            )
                        })
                });
                th::text(div(), t.text.xs)
                    .flex_none()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .h(px_(t.heights.status_bar))
                    .w_full()
                    .px(px_(t.space.s3))
                    .bg(c(t.status_bar.bg))
                    .border_t(px_(t.borders.hairline))
                    .border_color(c(t.status_bar.border))
                    .text_color(c(t.status_bar.fg))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px_(t.space.s4))
                            .min_w_0()
                            .overflow_hidden()
                            .child(
                                div()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .font_family(mono)
                                    .child(tab.origin_or_cwd().to_string()),
                            )
                            .when_some(git_el, |d, e| d.child(e))
                            .when_some(agf_el, |d, e| d.child(e)),
                    )
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .flex_row()
                            .items_center()
                            .child(self.dnd_toggle(t, cx))
                            .child(match summary.clone() {
                                Some(v) => summary_el(t, v).into_any_element(),
                                None => div()
                                    .flex_none()
                                    .ml(px_(t.space.s4))
                                    .child(if n == 1 {
                                        "1 sesión".to_string()
                                    } else {
                                        format!("{n} sesiones")
                                    })
                                    .into_any_element(),
                            }),
                    )
            });
        // Con «Panel» activo la barra de estado solo lleva el resumen de sesiones.
        let status = status.or_else(|| {
            self.panel_active.then(|| {
                th::text(div(), t.text.xs)
                    .flex_none()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_end()
                    .h(px_(t.heights.status_bar))
                    .w_full()
                    .px(px_(t.space.s3))
                    .bg(c(t.status_bar.bg))
                    .border_t(px_(t.borders.hairline))
                    .border_color(c(t.status_bar.border))
                    .text_color(c(t.status_bar.fg))
                    .child(self.dnd_toggle(t, cx))
                    .child(match summary.clone() {
                        Some(v) => summary_el(t, v).into_any_element(),
                        None => div().child("Sin sesiones activas").into_any_element(),
                    })
            })
        });
        // Story 38 (S54): título del sistema = «AGCIA — {proyecto}» y barra propia (nombre = proyecto de la pestaña activa).
        let project = self
            .ws
            .tabs
            .get(active)
            .filter(|_| !self.special())
            .map(title);
        crate::window_frame::sync_title(window, project.as_deref());
        // Story 44: botón «Archivo» y su desplegable (anclado bajo el botón; con barra nativa, en la esquina de la ventana).
        let menu_v =
            if self.file_menu.is_some() || self.help_menu.is_some() || self.tab_menu.is_some() {
                crate::motion::step(&mut self.menu_motion, window)
            } else {
                1.0
            };
        let menu_el = self
            .file_menu
            .as_ref()
            .map(|m| self.render_file_menu(m, menu_v, cx));
        let help_el = self
            .help_menu
            .is_some()
            .then(|| self.render_help_menu(menu_v, cx));
        let (menu_in_bar, menu_floating) = if crate::window_frame::custom() {
            (menu_el, None)
        } else {
            (None, menu_el)
        };
        let (help_in_bar, help_floating) = if crate::window_frame::custom() {
            (help_el, None)
        } else {
            (None, help_el)
        };
        let titlebar = crate::window_frame::custom().then(|| {
            let me = cx.weak_entity();
            let me2 = me.clone();
            let file = crate::window_frame::BarMenu {
                id: "titlebar-archivo",
                label: file_menu::FILE_LABEL,
                open: self.file_menu.is_some(),
                on_toggle: Box::new(move |w, cx| {
                    let _ = me.update(cx, |this, cx| this.toggle_file_menu(w, cx));
                }),
                menu: menu_in_bar,
            };
            let help = crate::window_frame::BarMenu {
                id: "titlebar-ayuda",
                label: file_menu::HELP_LABEL,
                open: self.help_menu.is_some(),
                on_toggle: Box::new(move |w, cx| {
                    let _ = me2.update(cx, |this, cx| this.toggle_help_menu(w, cx));
                }),
                menu: help_in_bar,
            };
            crate::window_frame::titlebar(project.as_deref(), file, help, window, cx)
        });
        let tab_menu_el = self.render_tab_menu(menu_v, cx);
        let dialog = self.confirm.as_ref().map(|d| self.render_confirm(d, cx));
        let editor_dialog = self
            .ws
            .tabs
            .get(active)
            .and_then(|t| self.viewers.get(&t.session))
            .and_then(|v| v.read(cx).dialog_view());
        let tree_dialog = self
            .ws
            .tabs
            .get(active)
            .and_then(|t| self.trees.get(&t.session))
            .and_then(|v| v.read(cx).dialog_view());
        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .font_family(crate::fonts::ui_family())
            .text_color(c(t.fg.primary))
            .bg(c(t.bg.base))
            .track_focus(&self.focus)
            // Un clic en otro destino invalida incluso una consulta de tmux en vuelo.
            // Capturar antes de que el árbol o un terminal detengan la propagación.
            .capture_any_mouse_down(cx.listener(|this, _: &MouseDownEvent, _, _| {
                this.focus_gen += 1;
            }))
            .on_any_mouse_down(cx.listener(|this, _e: &MouseDownEvent, _w, cx| {
                this.dismiss_palette(cx);
                this.dismiss_history(cx);
                this.close_help_menu(false, cx);
                this.close_tab_menu(false, cx);
                this.cancel_rename(false, cx); // clic fuera: cancela (los clics de la propia caja no llegan aqui)
                this.close_file_menu(false, cx); // clic fuera: el clic decide el foco (los del propio menú no llegan aquí)
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _e: &MouseUpEvent, _w, cx| this.end_drag(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _e: &MouseUpEvent, _w, cx| this.end_drag(cx)),
            )
            .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, w, cx| {
                this.focus_gen += 1;
                this.on_key_gate(ev, w, cx)
            }))
            .when_some(titlebar, |d, tb| d.child(tb))
            .when(!monitor_on, |d| d.child(bar))
            .when_some(self.workspace_indicator(cx), |d, indicator| {
                d.child(indicator)
            })
            .when_some(helper_banner.filter(|_| !monitor_on), |d, b| d.child(b))
            .child(self.with_remote_panel(body, window, cx))
            .when_some(self.render_android(window, cx), |d, panel| d.child(panel))
            .when_some(status.filter(|_| !monitor_on), |d, s| d.child(s))
            .when_some(self.palette.as_ref().map(|p| p.view.clone()), |d, v| {
                d.child(v)
            })
            .when_some(self.history_view(), |d, v| d.child(v))
            .when_some(self.ask_view(), |d, v| d.child(v))
            .when_some(self.send_to_view(), |d, v| d.child(v))
            .when_some(self.queue_ed_view(), |d, v| d.child(v))
            .when_some(self.task_run_view(), |d, v| d.child(v))
            .when_some(self.layout_save_view(), |d, v| d.child(v))
            .when_some(self.layout_apply_view(), |d, v| d.child(v))
            .when_some(menu_floating, |d, m| {
                d.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .child(deferred(m).with_priority(1)),
                )
            })
            .when_some(help_floating, |d, m| {
                d.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .child(deferred(m).with_priority(1)),
                )
            })
            .when_some(tab_menu_el, |d, m| d.child(m))
            .when_some(self.render_diag(cx), |d, v| d.child(v))
            .when_some(self.render_git_review(cx), |d, v| d.child(v))
            .when_some(dialog, |d, v| d.child(v))
            .when_some(editor_dialog, |d, v| d.child(v))
            .when_some(tree_dialog, |d, v| d.child(v))
    }
}

impl WorkspaceView {
    /// Story 112 (FR-88): interruptor «No molestar» de la barra de estado (tokens `status_bar`). Activo = «No molestar» con el
    /// color principal; inactivo = «Avisos» atenuado. El clic lo alterna igual que Ajustes y la paleta.
    fn dnd_toggle(&self, t: &'static agm_theme::Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let on = crate::settings_view::dnd();
        div()
            .id("barra-dnd")
            .flex_none()
            .cursor_pointer()
            .text_color(th::color(if on {
                t.status_bar.fg
            } else {
                t.status_bar.fg_muted
            }))
            .hover(|s| s.text_color(th::color(t.status_bar.fg)))
            .flex()
            .items_center()
            .gap(px(t.space.s1))
            .child(glyph(if on { Icon::Muted } else { Icon::Bell }))
            .child(if on { "No molestar" } else { "Avisos" })
            .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| this.toggle_dnd(cx)))
    }

    /// Cuerpo de una pestaña de proyecto (story 57): `[árbol | divisor] [visor | divisor] terminales`. Los dos divisores
    /// son arrastrables (`divider.rs`); el árbol mide `ws.tree_w` y el visor `split · ancho` (ambos acotados al pintar,
    /// así que cualquier ancho de ventana respeta mínimos/máximos).
    fn render_body_row(
        &mut self,
        tree: Option<Entity<TreeView>>,
        viewer: Option<Entity<CodeView>>,
        panes_el: AnyElement,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let vw = f32::from(window.viewport_size().width);
        let dragging = self.div_drag;
        let reset = |id: DividerId, cx: &mut Context<Self>| {
            let me = cx.weak_entity();
            move |_w: &mut Window, app: &mut App| {
                let _ = me.update(app, |this, cx| this.reset_divider(id, cx));
            }
        };
        let tree_v = if tree.is_some() {
            crate::motion::step(&mut self.tree_motion, window)
        } else {
            1.0
        };
        let tree_focus = self.focus_motion.level(|focus| *focus == BodyFocus::Tree);
        let theme = cx.theme();
        let tree_w = self.tree_width(vw, cx);
        let main_w = if tree.is_some() {
            vw - tree_w - agm_core::layout::SEP
        } else {
            vw
        };
        let editor_max = self
            .ws
            .tabs
            .get(self.ws.active)
            .is_some_and(|t| self.viewer_maximized.contains(&t.session));
        let main = match viewer {
            Some(v) => {
                // Story 62 (FR-48): color y letra git del archivo abierto, según el estado vigente del árbol de la pestaña.
                let deco = self
                    .ws
                    .tabs
                    .get(self.ws.active)
                    .and_then(|t| self.trees.get(&t.session))
                    .and_then(|tr| tr.read(cx).deco_of(v.read(cx).path()));
                let ggen = self
                    .ws
                    .tabs
                    .get(self.ws.active)
                    .and_then(|t| self.trees.get(&t.session))
                    .map_or(0, |tr| tr.read(cx).git_gen());
                if editor_max {
                    v.update(cx, |v, cx| {
                        v.set_avail_w(main_w);
                        v.set_maximized(true);
                        v.set_git(deco);
                        v.set_git_gen(ggen, cx);
                    });
                    div().flex_1().min_w_0().h_full().flex().child(v)
                } else {
                    let avail = (main_w - agm_core::layout::SEP).max(1.);
                    let split = self
                        .ws
                        .tabs
                        .get(self.ws.active)
                        .and_then(|t| t.split)
                        .unwrap_or(divider::DEFAULT_SPLIT);
                    let viewer_w =
                        divider::clamp_ratio(split, avail, divider::VIEWER_MIN, divider::TERM_MIN)
                            * avail;
                    v.update(cx, |v, cx| {
                        v.set_avail_w(viewer_w);
                        v.set_maximized(false);
                        v.set_git(deco);
                        v.set_git_gen(ggen, cx); // story 142: refresca las marcas de diff solo si cambió la señal
                    });
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .flex()
                        .flex_row()
                        .on_drag_move::<DivDrag>(cx.listener(
                            move |this, ev: &DragMoveEvent<DivDrag>, w, cx| {
                                if ev.drag(cx).0 != DividerId::Viewer {
                                    return;
                                }
                                let a_px = f32::from(ev.event.position.x - ev.bounds.origin.x)
                                    - agm_core::layout::SEP / 2.;
                                let avail = f32::from(ev.bounds.size.width) - agm_core::layout::SEP;
                                this.set_divider(
                                    DividerId::Viewer,
                                    a_px,
                                    f32::from(w.viewport_size().width),
                                    avail,
                                    cx,
                                );
                            },
                        ))
                        .child(div().w(px(viewer_w)).h_full().flex_none().flex().child(v))
                        .child(divider::handle(
                            DividerId::Viewer,
                            dragging == Some(DividerId::Viewer),
                            reset(DividerId::Viewer, cx),
                            cx,
                        ))
                        .child(div().flex_1().min_w_0().h_full().child(panes_el))
                }
            }
            None => div().flex_1().min_w_0().h_full().child(panes_el),
        };
        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_row()
            .on_drag_move::<DivDrag>(cx.listener(
                move |this, ev: &DragMoveEvent<DivDrag>, w, cx| {
                    if ev.drag(cx).0 != DividerId::Tree {
                        return;
                    }
                    let a_px = f32::from(ev.event.position.x - ev.bounds.origin.x)
                        - agm_core::layout::SEP / 2.;
                    this.set_divider(
                        DividerId::Tree,
                        a_px,
                        f32::from(w.viewport_size().width),
                        0.,
                        cx,
                    );
                },
            ))
            .when_some(tree, |d, t| {
                d.child(
                    div()
                        .w(px(tree_w))
                        .h_full()
                        .flex_none()
                        .overflow_hidden()
                        .relative()
                        .opacity(crate::motion::reveal_opacity(tree_v, 0.65))
                        .child(t)
                        .when(tree_focus > 0.0, |tree| {
                            tree.child(
                                div()
                                    .absolute()
                                    .top_0()
                                    .bottom_0()
                                    .right_0()
                                    .w(px(theme.borders.hairline))
                                    .bg(th::color(theme.focus).opacity(tree_focus)),
                            )
                        }),
                )
                .child(divider::handle(
                    DividerId::Tree,
                    dragging == Some(DividerId::Tree),
                    reset(DividerId::Tree, cx),
                    cx,
                ))
            })
            .child(main)
    }

    /// Diálogo de confirmación (UX §5, maqueta `Componentes`): nivel 2, 400 px, radio `lg`, relleno `s5`, velo al 55 %.
    /// Cancelar (secundario) tiene el foco inicial; confirmar es secundario con borde y texto `status.error`
    /// (destruye): nunca un botón rojo relleno. Esc cancela.
    fn render_confirm(&self, d: &CloseConfirm, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        let c = th::color;
        let n = d.sessions;
        let mut body = if n == 1 {
            "Se terminará 1 sesión de terminal.".to_string()
        } else {
            format!("Se terminarán {n} sesiones de terminal.")
        };
        if d.unknown {
            body.push_str(" No se pudo comprobar si hay programas en ejecución.");
        } else if d.procs.is_empty() {
            // Cierre únicamente con cola pendiente (sin procesos activos).
        } else if n == 1 {
            body.push_str(&format!(
                " Tiene en ejecución {}.",
                d.procs.first().cloned().unwrap_or_default()
            ));
        } else if d.procs.len() == 1 {
            body.push_str(&format!(" Una tiene en ejecución {}.", d.procs[0]));
        } else {
            let mut u = d.procs.clone();
            u.sort();
            u.dedup();
            body.push_str(&format!(
                " {} tienen programas en ejecución ({}).",
                d.procs.len(),
                u.join(", ")
            ));
        }
        let mut hl = Vec::new();
        if d.agent_active {
            body.push_str(" Se perderá el turno en curso. Podrás buscar la conversación en ");
            let start = body.len();
            body.push_str("Historial");
            hl.push((
                start..body.len(),
                HighlightStyle {
                    color: Some(c(t.fg.primary)),
                    ..Default::default()
                },
            ));
            body.push('.');
        }
        if d.queue_items > 0 {
            let nq = d.queue_sessions.len();
            if nq <= 1 {
                body.push_str(&format!(
                    " Hay {} prompt(s) pendientes en la cola de esta sesión.",
                    d.queue_items
                ));
            } else {
                body.push_str(&format!(
                    " Hay {} prompt(s) pendientes en {nq} colas de esta pestaña.",
                    d.queue_items
                ));
            }
        }
        let button =
            |id: &'static str, label: &'static str, focused: bool, color: u32, border: u32| {
                let mut b = th::text(div().id(id), t.text.sm)
                    .font_weight(th::weight(t.text.md.weight))
                    .flex()
                    .items_center()
                    .h(px(t.heights.button))
                    .px(px(t.space.s3))
                    .rounded(px(t.radii.md))
                    .border(px(t.borders.hairline))
                    .border_color(c(border))
                    .bg(c(t.bg.raised))
                    .text_color(c(color))
                    .cursor_pointer()
                    .hover(|s| s.bg(c(t.bg.overlay)))
                    .child(label);
                if focused {
                    b = b.shadow(vec![th::ring(c(t.focus), t.borders.marker)]);
                }
                b
            };
        let check = div()
            .id("no-preguntar")
            .flex()
            .flex_row()
            .items_center()
            .gap(px(t.space.s2))
            .cursor_pointer()
            .child({
                let mut bx = div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(t.heights.checkbox))
                    .rounded(px(t.radii.sm))
                    .border(px(t.borders.hairline))
                    .border_color(c(if d.dont_ask {
                        t.accent.base
                    } else {
                        t.border.strong
                    }))
                    .when(d.dont_ask, |b| {
                        b.bg(c(t.accent.base))
                            .text_color(c(t.accent.on_accent))
                            .child("✓")
                    });
                if d.focus == 1 {
                    bx = bx.shadow(vec![th::ring(c(t.focus), t.borders.marker)]);
                }
                bx
            })
            .child(
                th::text(div(), t.text.sm)
                    .text_color(c(t.fg.secondary))
                    .child("No volver a preguntar"),
            )
            .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| {
                if let Some(d) = this.confirm.as_mut() {
                    d.dont_ask = !d.dont_ask;
                    d.focus = 1;
                    cx.notify();
                }
            }));
        let keep_queue_check = (!d.queue_sessions.is_empty()).then(|| {
            div()
                .id("conservar-cola")
                .flex()
                .flex_row()
                .items_center()
                .gap(px(t.space.s2))
                .cursor_pointer()
                .child({
                    let mut bx = div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(t.heights.checkbox))
                        .rounded(px(t.radii.sm))
                        .border(px(t.borders.hairline))
                        .border_color(c(if d.keep_queue {
                            t.accent.base
                        } else {
                            t.border.strong
                        }))
                        .when(d.keep_queue, |b| {
                            b.bg(c(t.accent.base))
                                .text_color(c(t.accent.on_accent))
                                .child("✓")
                        });
                    if d.focus == 2 {
                        bx = bx.shadow(vec![th::ring(c(t.focus), t.borders.marker)]);
                    }
                    bx
                })
                .child(
                    th::text(div(), t.text.sm)
                        .text_color(c(t.fg.secondary))
                        .child("Conservar la cola de prompts (para reanudar más tarde)"),
                )
                .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| {
                    if let Some(d) = this.confirm.as_mut() {
                        d.keep_queue = !d.keep_queue;
                        d.focus = 2;
                        cx.notify();
                    }
                }))
        });
        let card = div()
            .id("dialogo-cerrar")
            .w(px(t.widths.dialog))
            .flex()
            .flex_col()
            .gap(px(t.space.s4))
            .p(px(t.space.s5))
            .bg(c(t.bg.overlay))
            .border(px(t.borders.hairline))
            .border_color(c(t.border.default))
            .rounded(px(t.radii.lg))
            .shadow(vec![th::shadow(t.elevation.level2)])
            .on_any_mouse_down(|_e, _w, cx| cx.stop_propagation())
            .child(
                th::text(div(), t.text.lg)
                    .text_color(c(t.fg.primary))
                    .child(match &d.pane {
                        Some((_, label)) => format!("¿Cerrar el terminal «{label}»?"),
                        None => format!("¿Cerrar «{}»?", d.project),
                    }),
            )
            .child(
                th::text(div(), t.text.base)
                    .text_color(c(t.fg.secondary))
                    .child(StyledText::new(body).with_highlights(hl)),
            )
            .when(d.ask_dont_ask, |el| el.child(check))
            .when_some(keep_queue_check, |el, kc| el.child(kc))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .justify_end()
                    .gap(px(t.space.s2))
                    .child(
                        button(
                            "cancelar",
                            "Cancelar",
                            d.focus == 0,
                            t.fg.primary,
                            t.border.strong,
                        )
                        .on_click(
                            cx.listener(|this, _e: &ClickEvent, _w, cx| this.cancel_close(cx)),
                        ),
                    )
                    .child(
                        button(
                            "terminar",
                            "Cerrar y terminar",
                            d.focus == 3,
                            t.status.error.fg,
                            t.status.error.fg,
                        )
                        .on_click(
                            cx.listener(|this, _e: &ClickEvent, _w, cx| this.confirm_close(cx)),
                        ),
                    ),
            );
        div()
            .id("velo")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(th::alpha(t.scrim))
            .on_any_mouse_down(cx.listener(|this, _e: &MouseDownEvent, _w, cx| {
                this.cancel_close(cx);
                cx.stop_propagation();
            }))
            .child(card)
    }
}

/// El borde mantiene el espacio reservado; solo cambian el fondo y el color del indicador.
fn tab_selection(tab: Stateful<Div>, level: f32, on: bool, t: &agm_theme::Theme) -> Stateful<Div> {
    tab.border_b(px(t.borders.marker))
        .border_color(th::color(t.accent.base).opacity(level))
        .bg(crate::motion::mix(
            th::color(t.bg.base),
            th::color(t.bg.raised),
            level,
        ))
        .when(!on, |tab| {
            tab.hover(|s| {
                s.bg(th::color(t.bg.raised))
                    .text_color(th::color(t.fg.primary))
            })
        })
}

fn watch_tree_focus(
    watch: &mut Option<(FocusHandle, Subscription, Subscription)>,
    focus: Option<&FocusHandle>,
    window: &mut Window,
    cx: &mut Context<WorkspaceView>,
) {
    if watch.as_ref().map(|(handle, _, _)| handle) == focus {
        return;
    }
    *watch = focus.map(|handle| {
        let on = cx.on_focus_in(handle, window, |_this, _w, cx| cx.notify());
        let off = cx.on_focus_out(handle, window, |_this, _e, _w, cx| cx.notify());
        (handle.clone(), on, off)
    });
}
