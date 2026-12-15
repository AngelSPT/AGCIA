//! Story 154 (v1.9, FR-105, S327/S328): selector «Historial de sesiones» de un proyecto (`Ctrl+Shift+A`, paleta, tarjeta del Panel).
//!
//! - La lista se pide UNA vez al abrir (en un hilo de fondo, nunca en el de UI) y otra solo si el usuario pulsa «Reintentar» tras
//!   un fallo: sin sondeo ni temporizadores en reposo. Buscar y filtrar por fecha es local (`agm_core::history::Model`).
//! - Los mensajes de cada sesión se cuentan de forma perezosa solo para las primeras filas del filtro (una petición a la vez,
//!   cada id una sola vez).
//! - «Reanudar» emite `HistoryEvent::Resume` con los argumentos validados (`agm_core::history::resume_args_for`); abrir el panel nuevo es
//!   cosa de la pestaña (`add_pane_with`), la sesión actual no se toca.
//! - Texto: igual que la paleta, entra por WM_CHAR/IME (`commit`/`preedit`); privacidad: los títulos solo viven en memoria.
use crate::theme::{self as th, ActiveTheme};
use agm_core::history::{self, Failure, Load, Model, Page, View};
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::sync::Arc;

/// Pide las sesiones del proyecto; `count` = ids cuyos mensajes se cuentan. Bloqueante: SIEMPRE en un hilo de fondo.
pub type Fetch = Arc<dyn Fn(&[String]) -> Result<Page, Failure> + Send + Sync>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HistoryEvent {
    /// Esc / Ctrl+Shift+A: cerrar sin elegir.
    Close,
    /// «Reanudar»: id de la sesión, agente propietario y argumentos de arranque (validados).
    Resume(String, agm_core::claude::AgentId, Vec<String>),
}

pub struct HistoryView {
    project: String,
    model: Model,
    preedit: String,
    fetch: Fetch,
    log: Arc<dyn Fn(String)>,
    appear: crate::motion::Motion,
}

impl EventEmitter<HistoryEvent> for HistoryView {}

fn clean(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).collect()
}

fn now_secs() -> u64 {
    agm_core::clock::now_ms() / 1000
}

impl HistoryView {
    pub fn new(
        project: String,
        fetch: Fetch,
        log: Arc<dyn Fn(String)>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut v = HistoryView {
            project,
            model: Model::new(),
            preedit: String::new(),
            fetch,
            log,
            appear: crate::motion::entrance_motion(cx.theme()),
        };
        v.load(cx);
        v
    }

    /// Pide la lista en segundo plano (una sola petición; el resultado llega por `loaded`/`failed`).
    fn load(&mut self, cx: &mut Context<Self>) {
        let fetch = self.fetch.clone();
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move { fetch(&[]) })
                .await;
            let _ = this.update(cx, |v, cx| {
                match r {
                    Ok(p) => {
                        (v.log)(format!("historial: {} sesiones", p.sessions.len()));
                        v.model.loaded(p);
                    }
                    Err(f) => {
                        (v.log)(format!("historial: sin lista ({f:?})"));
                        v.model.failed(f);
                    }
                }
                v.request_counts(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Conteo perezoso de mensajes: como mucho una petición en vuelo y cada id una vez (`Model::next_count_request`).
    fn request_counts(&mut self, cx: &mut Context<Self>) {
        let Some(ids) = self.model.next_count_request(now_secs()) else {
            return;
        };
        let fetch = self.fetch.clone();
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move { fetch(&ids) })
                .await;
            let _ = this.update(cx, |v, cx| {
                if v.model.counted(r.ok()) {
                    cx.notify();
                }
                // el filtro pudo cambiar mientras tanto: una petición más (solo ids nuevos, nunca repetidos)
                v.request_counts(cx);
            });
        })
        .detach();
    }

    /// Texto confirmado por WM_CHAR/IME.
    pub fn commit(&mut self, text: &str, cx: &mut Context<Self>) {
        self.preedit.clear();
        let t = clean(text);
        if !t.is_empty() {
            let mut q = self.model.text.clone();
            q.push_str(&t);
            self.model.set_text(q);
            self.request_counts(cx);
        }
        cx.notify();
    }

    pub fn preedit(&mut self, text: &str, cx: &mut Context<Self>) {
        self.preedit = clean(text);
        cx.notify();
    }

    /// Reanuda la fila seleccionada: emite el evento o deja el aviso del modelo (Gemini no soporta reanudar por id).
    fn resume(&mut self, cx: &mut Context<Self>) {
        let now = now_secs();
        let agent = self.model.selected_agent(now);
        if !crate::panel_view::supports_resume(agent) {
            self.model.notice =
                Some("Gemini CLI no soporta reanudar sesiones por identificador.".to_string());
            cx.notify();
            return;
        }
        match self.model.resume_selected(now) {
            Ok((id, args)) => {
                (self.log)(format!(
                    "historial: reanudar sesión elegida ({})",
                    agent.id()
                ));
                cx.emit(HistoryEvent::Resume(id, agent, args));
            }
            Err(_) => cx.notify(),
        }
    }

    fn pick(&mut self, i: usize, cx: &mut Context<Self>) {
        self.model.sel = i;
        self.resume(cx);
    }

    fn retry(&mut self, cx: &mut Context<Self>) {
        if self.model.retry() {
            self.load(cx);
        }
    }

    /// Tecla con el selector abierto: `true` = consumida (no sigue al terminal ni a los atajos); las teclas de texto no se consumen.
    pub fn key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let ks = &ev.keystroke;
        let m = &ks.modifiers;
        let now = now_secs();
        match ks.key.as_str() {
            "escape" => cx.emit(HistoryEvent::Close),
            "a" if m.control && m.shift => cx.emit(HistoryEvent::Close),
            "enter" => match self.model.load {
                Load::Failed(_) => self.retry(cx),
                Load::Ready => self.resume(cx),
                Load::Loading => {}
            },
            "tab" => {
                self.model.cycle_range();
                self.request_counts(cx);
            }
            "down" => self.model.move_sel(1, now),
            "up" => self.model.move_sel(-1, now),
            "pagedown" => self.model.move_sel(history::ROWS as isize - 1, now),
            "pageup" => self.model.move_sel(-(history::ROWS as isize - 1), now),
            "home" if !m.control => self.model.move_sel(isize::MIN / 2, now),
            "end" if !m.control => self.model.move_sel(isize::MAX / 2, now),
            "backspace" if self.preedit.is_empty() => {
                let mut q = self.model.text.clone();
                if m.control {
                    q.clear();
                } else {
                    q.pop();
                }
                self.model.set_text(q);
                self.request_counts(cx);
            }
            _ if crate::keys::is_text_key(ks) => return false,
            _ => {}
        }
        cx.notify();
        true
    }
}

impl Render for HistoryView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let v = crate::motion::step(&mut self.appear, window);
        let t = cx.theme();
        let c = th::color;
        let now = now_secs();
        let off = agm_core::clock::local_offset_min(now * 1000);
        let view = self.model.view(now);
        let msg_row = |text: String| {
            th::text(div(), t.text.sm)
                .min_h(px(t.heights.palette_row))
                .px(px(t.space.s3))
                .py(px(t.space.s2))
                .flex()
                .items_center()
                .justify_center()
                .text_color(c(t.fg.secondary))
                // QA 154: los mensajes largos (error del helper) se ajustan al ancho de la caja en vez de salirse por ambos lados
                .child(div().min_w_0().text_center().child(text))
        };
        let mut list = div().py(px(t.space.s1)).flex().flex_col();
        match (&self.model.load, &view) {
            (Load::Loading, _) => list = list.child(msg_row("Cargando sesiones…".into())),
            (Load::Failed(f), _) => {
                list = list.child(msg_row(f.text())).child(
                    th::text(th::control_button("historial-reintentar", t), t.text.sm)
                        .h(px(t.heights.button))
                        .mx_auto()
                        .px(px(t.space.s3))
                        .rounded(px(t.radii.md))
                        .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| this.retry(cx)))
                        .child("Reintentar"),
                );
            }
            (Load::Ready, View::Empty) => {
                list = list.child(msg_row(
                    "Este proyecto aún no tiene sesiones para reanudar.".into(),
                ))
            }
            (Load::Ready, View::NoMatches) => {
                list = list.child(msg_row("Sin coincidencias con el filtro.".into()))
            }
            (Load::Ready, View::Items(_)) => {
                let vis = self.model.visible(now);
                let top = self.model.top.min(vis.len());
                for (k, s) in vis.iter().enumerate().skip(top).take(history::ROWS) {
                    let on = k == self.model.sel;
                    let title = s
                        .title
                        .as_deref()
                        .map(clean)
                        .filter(|t| !t.trim().is_empty())
                        .unwrap_or_else(|| format!("(sin título) {}", short(&s.id)));
                    let when = agm_core::work::fmt_time(s.mtime.saturating_mul(1000), off);
                    let meta = match history::messages_label(s) {
                        Some(m) => format!("{when} · {m}"),
                        None => when,
                    };
                    let ag = agm_core::claude::AgentId::from_name(s.agent.as_deref());
                    list = list.child(
                        th::text(div().id(("historial-fila", k)), t.text.base)
                            .h(px(t.heights.palette_row))
                            .pl(px(if on {
                                t.space.s3 - t.borders.marker
                            } else {
                                t.space.s3
                            }))
                            .pr(px(t.space.s3))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(t.space.s3))
                            .when(on, |d| {
                                d.bg(c(t.selection))
                                    .border_l(px(t.borders.marker))
                                    .border_color(c(t.accent.base))
                            })
                            .text_color(c(if on { t.fg.primary } else { t.fg.secondary }))
                            .child(crate::panel_view::agent_tag(t, ag))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(title),
                            )
                            .child(
                                th::text(div(), t.text.xs)
                                    .flex_none()
                                    .text_color(c(t.fg.muted))
                                    .child(meta),
                            )
                            .when(crate::panel_view::supports_resume(ag), |d| {
                                d.child(
                                    th::text(
                                        th::control_button(("historial-reanudar", k), t),
                                        t.text.sm,
                                    )
                                    .h(px(t.heights.button))
                                    .flex_none()
                                    .px(px(t.space.s3))
                                    .rounded(px(t.radii.md))
                                    .on_click(cx.listener(move |this, _e: &ClickEvent, _w, cx| {
                                        this.pick(k, cx)
                                    }))
                                    .child("Reanudar"),
                                )
                            }),
                    );
                }
            }
        }
        if let Some(n) = &self.model.notice {
            list = list.child(
                th::text(div(), t.text.sm)
                    .px(px(t.space.s3))
                    .py(px(t.space.s1))
                    .text_color(c(t.status.warn.fg))
                    .child(n.clone()),
            );
        }
        let q = &self.model.text;
        let shown = if q.is_empty() && self.preedit.is_empty() {
            div()
                .text_color(c(t.fg.muted))
                .child("Buscar por título, agente o id…")
        } else {
            div()
                .flex()
                .flex_row()
                .items_center()
                .child(q.clone())
                .when(!self.preedit.is_empty(), |d| {
                    d.child(div().underline().child(self.preedit.clone()))
                })
                .child(
                    div()
                        .ml(px(t.borders.hairline))
                        .w(px(t.borders.marker))
                        .h(px(t.text.md.size))
                        .bg(c(t.accent.base)),
                )
        };
        let count = match (&self.model.load, &view) {
            (Load::Ready, View::Items(v)) => Some(match v.len() {
                1 => "1 sesión".to_string(),
                n => format!("{n} sesiones"),
            }),
            _ => None,
        };
        let footer = if self.model.truncated {
            "Mostrando las más recientes (tope del helper)"
        } else {
            ""
        };
        div()
            .absolute()
            .top(relative(t.widths.palette_top))
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .child(
                div()
                    .w(px(t.widths.palette))
                    .on_any_mouse_down(|_e, _w, cx| cx.stop_propagation())
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .bg(c(t.bg.overlay))
                    .border(px(t.borders.hairline))
                    .border_color(c(t.border.default))
                    .rounded(px(t.radii.lg))
                    .shadow(vec![th::shadow(t.elevation.level2)])
                    .when(v < 1.0, |d| {
                        d.opacity(v)
                            .mt(px(crate::motion::slide_offset(v, t.space.s2)))
                    })
                    .child(
                        th::text(div(), t.text.sm)
                            .h(px(t.heights.palette_row))
                            .flex_none()
                            .px(px(t.space.s4))
                            .flex()
                            .flex_row()
                            .items_center()
                            .text_color(c(t.fg.secondary))
                            .child(format!("Historial de sesiones · {}", self.project)),
                    )
                    .child(
                        th::text(div(), t.text.md)
                            .h(px(t.heights.palette_field))
                            .flex_none()
                            .px(px(t.space.s4))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(t.space.s2))
                            .border_y(px(t.borders.hairline))
                            .border_color(c(t.border.default))
                            .text_color(c(t.fg.primary))
                            .child(div().flex_1().min_w_0().child(shown))
                            .when_some(count, |d, n| {
                                d.child(
                                    th::text(div(), t.text.xs)
                                        .flex_none()
                                        .text_color(c(t.fg.muted))
                                        .child(n),
                                )
                            })
                            .child(
                                th::text(div(), t.text.xs)
                                    .flex_none()
                                    .text_color(c(t.fg.secondary))
                                    .child(self.model.range.label()),
                            ),
                    )
                    .child(list)
                    .child(
                        th::text(div(), t.text.xs)
                            .h(px(t.heights.palette_row))
                            .flex_none()
                            .px(px(t.space.s4))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(t.space.s4))
                            .border_t(px(t.borders.hairline))
                            .border_color(c(t.border.default))
                            .text_color(c(t.fg.muted))
                            .child("↑↓ moverse")
                            .child("Enter reanudar")
                            .child("Tab fechas")
                            .child("Esc cerrar")
                            .when(!footer.is_empty(), |d| d.child(footer)),
                    ),
            )
    }
}

/// Primeros 8 caracteres del id (rótulo de una sesión sin título).
fn short(id: &str) -> String {
    id.chars().take(8).collect()
}

#[cfg(feature = "test-hooks")]
impl HistoryView {
    /// Pasos del guion de QA (`AGM_TEST_SCRIPT`): `hstate` anota el estado; `hq:<texto>` escribe en el filtro; `htab` cambia el
    /// rango de fechas; `hresume:<fila>` pulsa «Reanudar» en esa fila de la lista filtrada (0-based).
    pub fn test_step(&mut self, op: &str, arg: &str, cx: &mut Context<Self>) -> Option<String> {
        let now = now_secs();
        match op {
            "hq" => self.commit(arg, cx),
            "htab" => {
                self.model.cycle_range();
                self.request_counts(cx);
                cx.notify();
            }
            "hresume" => {
                if let Ok(k) = arg.parse::<usize>() {
                    self.pick(k, cx);
                }
            }
            _ => {}
        }
        (op == "hstate").then(|| {
            let vis = self.model.visible(now);
            format!(
                "script: historial carga={:?} total={} visibles={} sel={} texto={:?} rango={:?} aviso={:?} primeras={:?}",
                self.model.load,
                self.model.sessions.len(),
                vis.len(),
                self.model.sel,
                self.model.text,
                self.model.range,
                self.model.notice,
                vis.iter()
                    .take(4)
                    .map(|s| (s.id.clone(), history::messages_label(s)))
                    .collect::<Vec<_>>()
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{clean, short};
    use agm_core::claude::AgentId;
    use agm_core::history::{Model, Page};
    use agm_proto::TranscriptSession;

    #[test]
    fn el_texto_no_admite_controles_y_el_id_corto_es_de_8() {
        assert_eq!(clean("a\r\nb\u{1b}"), "ab");
        assert_eq!(short("0123456789abcdef"), "01234567");
        assert_eq!(short("ab"), "ab");
    }

    #[test]
    fn historial_soporta_filtro_chip_y_reanudacion_codex_y_opencode() {
        let mut m = Model::new();
        m.loaded(Page {
            sessions: vec![
                TranscriptSession {
                    id: "cx-1".into(),
                    agent: Some("codex".into()),
                    title: Some("Refactorizar parser".into()),
                    mtime: 200,
                    ..Default::default()
                },
                TranscriptSession {
                    id: "oc-1".into(),
                    agent: Some("opencode".into()),
                    title: Some("Corregir tests".into()),
                    mtime: 100,
                    ..Default::default()
                },
            ],
            truncated: false,
        });

        m.set_text("codex".into());
        assert_eq!(m.visible(500).len(), 1);
        assert_eq!(m.selected_agent(500), AgentId::Codex);
        assert!(crate::panel_view::supports_resume(AgentId::Codex));
        assert_eq!(
            m.resume_selected(500),
            Ok(("cx-1".into(), vec!["resume".into(), "cx-1".into()]))
        );

        m.set_text("opencode".into());
        assert_eq!(m.visible(500).len(), 1);
        assert_eq!(m.selected_agent(500), AgentId::OpenCode);
        assert!(crate::panel_view::supports_resume(AgentId::OpenCode));
        assert_eq!(
            m.resume_selected(500),
            Ok(("oc-1".into(), vec!["--session".into(), "oc-1".into()]))
        );
    }
}
