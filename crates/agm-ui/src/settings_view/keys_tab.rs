//! Sección «Atajos de teclado» de Ajustes (story 107, FR-90 b; S286, S287; architecture §16).
//!
//! - [`KeysModel`] es puro y está probado: lista de comandos reasignables por ámbito, grabación del chord pulsado, conflicto por
//!   ámbito con mensaje que nombra el comando, «Restablecer» por fila y global. No toca disco ni gpui.
//! - La vista (`impl SettingsView`) pinta la lista y traduce teclas/clics; cada cambio sale como [`SettingsEvent::Keys`] y el
//!   anfitrión lo guarda en `[keys]` de `config.toml` (`ConfigWriter`, que conserva comentarios) y fija la tabla efectiva.
use super::widgets;
use super::{SettingsEvent, SettingsView};
use crate::theme::{self as th, ActiveTheme};
use agm_core::shortcuts::{self, KeyChord, KeyMap, Reject, Scope, Shortcut};
use gpui::prelude::FluentBuilder;
use gpui::*;

/// Un cambio a guardar en `[keys]`: id del comando y chord nuevo (`None` = quitar la clave, vuelve al defecto).
pub type KeyChange = (&'static str, Option<String>);

/// Comandos reasignables, en el orden del registro (agrupados por ámbito al pintar).
pub fn rows() -> Vec<&'static Shortcut> {
    shortcuts::SHORTCUTS
        .iter()
        .filter(|s| shortcuts::is_reassignable(s.id))
        .collect()
}

/// Qué muestra la lista en cada posición: cabecera de ámbito o fila de comando (índice en [`rows`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Header(Scope),
    Row(usize),
}

pub fn layout() -> Vec<Item> {
    let mut out = Vec::new();
    let mut last: Option<Scope> = None;
    for (i, s) in rows().into_iter().enumerate() {
        if last != Some(s.scope) {
            out.push(Item::Header(s.scope));
            last = Some(s.scope);
        }
        out.push(Item::Row(i));
    }
    out
}

/// Pulsación entregada a la grabación (lo que importa de un `KeyDownEvent`).
#[derive(Clone, Debug, Default)]
pub struct Pressed {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub platform: bool,
    pub key: String,
    /// Carácter que produjo la pulsación (AltGr: `Ctrl+Alt` + carácter es texto, nunca un atajo).
    pub key_char: Option<String>,
}

/// Resultado de una pulsación durante la grabación.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Nada que hacer (solo un modificador).
    Ignored,
    /// Esc: grabación cancelada.
    Cancelled,
    /// Rechazado (mensaje en el modelo): se sigue grabando.
    Rejected,
    /// Aplicado: hay que guardar estos cambios.
    Applied(Vec<KeyChange>),
}

/// Mensaje de la última acción (texto y si es un error).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub text: String,
    pub error: bool,
}

#[derive(Clone, Debug)]
pub struct KeysModel {
    pub map: KeyMap,
    /// El foco del teclado está en la lista de atajos (no en los campos del formulario).
    pub focus: bool,
    /// Fila seleccionada (índice en [`rows`]).
    pub sel: usize,
    /// Grabando el atajo de la fila `sel`.
    pub recording: bool,
    pub msg: Option<Message>,
}

impl KeysModel {
    pub fn new(map: KeyMap) -> Self {
        KeysModel {
            map,
            focus: false,
            sel: 0,
            recording: false,
            msg: None,
        }
    }

    pub fn len(&self) -> usize {
        rows().len()
    }

    pub fn current(&self) -> &'static Shortcut {
        let r = rows();
        r[self.sel.min(r.len() - 1)]
    }

    pub fn move_sel(&mut self, delta: i32) {
        if self.recording {
            return;
        }
        let n = self.len() as i32;
        self.sel = (self.sel as i32 + delta).clamp(0, n - 1) as usize;
        self.msg = None;
    }

    pub fn select(&mut self, i: usize) {
        if self.recording && i != self.sel {
            self.cancel();
        }
        if !self.recording {
            self.sel = i.min(self.len() - 1);
            self.msg = None;
        }
    }

    pub fn begin_record(&mut self) {
        self.recording = true;
        self.msg = None;
    }

    pub fn cancel(&mut self) {
        self.recording = false;
        self.msg = None;
    }

    /// Pulsación durante la grabación del atajo de la fila seleccionada.
    pub fn press(&mut self, p: &Pressed) -> Outcome {
        if !self.recording {
            return Outcome::Ignored;
        }
        if p.key == "escape" && !(p.ctrl || p.alt || p.shift || p.platform) {
            self.cancel();
            return Outcome::Cancelled;
        }
        let Some(chord) = KeyChord::from_keystroke(p.ctrl, p.alt, p.shift, p.platform, &p.key)
        else {
            return Outcome::Ignored;
        };
        let sc = self.current();
        // AltGr llega como Ctrl+Alt y la pulsación produce un carácter: es texto (AC4 de FR-90), no un atajo.
        let rejected =
            if shortcuts::is_altgr_text(p.ctrl, p.alt, p.key_char.as_deref()) && p.ctrl && p.alt {
                Some(Reject::AltGr)
            } else {
                self.map.check(sc.id, &chord).err()
            };
        if let Some(r) = rejected {
            self.msg = Some(Message {
                text: r.message(&chord),
                error: true,
            });
            return Outcome::Rejected;
        }
        let value = self.map.set(sc.id, chord.clone());
        self.recording = false;
        self.msg = Some(Message {
            text: format!("«{}» ahora es {}", sc.desc, chord),
            error: false,
        });
        Outcome::Applied(vec![(sc.id, value)])
    }

    /// Restablece la fila `i` a su atajo por defecto. Vacío si ya lo estaba.
    pub fn reset_row(&mut self, i: usize) -> Vec<KeyChange> {
        let r = rows();
        let sc = r[i.min(r.len() - 1)];
        self.recording = false;
        if self.map.reset(sc.id) {
            self.msg = Some(Message {
                text: format!("«{}» vuelve a {}", sc.desc, sc.keys),
                error: false,
            });
            vec![(sc.id, None)]
        } else {
            self.msg = Some(Message {
                text: format!("«{}» ya usa su atajo por defecto ({})", sc.desc, sc.keys),
                error: false,
            });
            Vec::new()
        }
    }

    /// Restablece todos los atajos.
    pub fn reset_all(&mut self) -> Vec<KeyChange> {
        self.recording = false;
        let ids = self.map.reset_all();
        self.msg = Some(Message {
            text: if ids.is_empty() {
                "Todos los atajos ya usan su valor por defecto".to_string()
            } else {
                format!("Atajos restablecidos ({})", ids.len())
            },
            error: false,
        });
        ids.into_iter().map(|id| (id, None)).collect()
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Vista
// ---------------------------------------------------------------------------------------------------------------------
impl SettingsView {
    /// Hay una grabación en curso: el anfitrión entrega TODAS las teclas a la vista (también las reservadas al resto).
    pub fn recording(&self) -> bool {
        self.keys.recording || self.tasks.is_recording()
    }

    /// Posición del hijo del contenedor desplazable que corresponde a la fila `i` (para mantenerla a la vista).
    pub(super) fn key_child_index(&self, i: usize) -> usize {
        let pos = layout()
            .iter()
            .position(|it| *it == Item::Row(i))
            .unwrap_or(0);
        self.lead_children() + super::Group::ALL.len() + 1 + pos
    }

    pub(super) fn scroll_to_key(&self) {
        self.scroll
            .scroll_to_item(self.key_child_index(self.keys.sel));
    }

    fn emit_keys(&mut self, changes: Vec<KeyChange>, cx: &mut Context<Self>) {
        self.scroll_to_key();
        if !changes.is_empty() {
            cx.emit(SettingsEvent::Keys(self.keys.map.clone(), changes));
        }
        cx.notify();
    }

    /// Teclado con el foco en la lista de atajos. `true` = consumida.
    pub(super) fn keys_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let ks = &ev.keystroke;
        let md = &ks.modifiers;
        if self.keys.recording {
            let p = Pressed {
                ctrl: md.control,
                alt: md.alt,
                shift: md.shift,
                platform: md.platform,
                key: ks.key.clone(),
                key_char: ks.key_char.clone(),
            };
            if let Outcome::Applied(ch) = self.keys.press(&p) {
                self.emit_keys(ch, cx);
            }
            // el aviso (franja inferior) reduce la zona visible: la fila vuelve a quedar a la vista
            self.scroll_to_key();
            cx.notify();
            return true;
        }
        let plain = !md.control && !md.alt && !md.platform;
        match ks.key.as_str() {
            "escape" if plain => cx.emit(SettingsEvent::Close),
            // pasada la última fila: la sección de plantillas de prompt (story 156)
            "down" | "tab" if plain && !md.shift && self.keys.sel + 1 >= self.keys.len() => {
                self.keys.msg = None;
                self.tpl_enter();
            }
            "down" if plain => {
                self.keys.move_sel(1);
                self.scroll_to_key();
            }
            "tab" if plain && !md.shift => {
                self.keys.move_sel(1);
                self.scroll_to_key();
            }
            "up" | "tab" if plain => {
                if self.keys.sel == 0 {
                    // de vuelta al formulario: último campo
                    self.keys.focus = false;
                    self.keys.msg = None;
                    self.m.last();
                    self.scroll_to_selected();
                } else {
                    self.keys.move_sel(-1);
                    self.scroll_to_key();
                }
            }
            "home" if plain => {
                self.keys.sel = 0;
                self.keys.msg = None;
                self.scroll_to_key();
            }
            "end" if plain => {
                self.keys.sel = self.keys.len() - 1;
                self.keys.msg = None;
                self.scroll_to_key();
            }
            "enter" | "space" if plain => self.keys.begin_record(),
            "delete" | "backspace" if plain => {
                let ch = self.keys.reset_row(self.keys.sel);
                self.emit_keys(ch, cx);
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    fn click_key_row(&mut self, i: usize, cx: &mut Context<Self>) {
        if self.m.edit.is_some() {
            self.commit(cx);
            if self.m.edit.is_some() {
                return;
            }
        }
        self.tpl.focus = false;
        self.tpl.edit = None;
        self.tasks.focus = false;
        self.tasks.edit = None;
        self.layouts.focus = false;
        self.layouts.edit = None;
        self.keys.focus = true;
        self.keys.select(i);
        cx.notify();
    }

    fn click_record(&mut self, i: usize, cx: &mut Context<Self>) {
        self.click_key_row(i, cx);
        if self.keys.sel == i {
            self.keys.begin_record();
        }
        cx.notify();
    }

    fn click_reset_row(&mut self, i: usize, cx: &mut Context<Self>) {
        self.click_key_row(i, cx);
        let ch = self.keys.reset_row(i);
        self.emit_keys(ch, cx);
    }

    fn click_reset_all(&mut self, cx: &mut Context<Self>) {
        self.tpl.focus = false;
        self.tasks.focus = false;
        self.layouts.focus = false;
        self.keys.focus = true;
        let ch = self.keys.reset_all();
        self.emit_keys(ch, cx);
    }

    /// Hijos de la zona desplazable para la sección: cabecera, y por cada ámbito su título y sus filas (un hijo por fila para
    /// que `scroll_to_item` mantenga a la vista la seleccionada).
    pub(super) fn keys_children(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = cx.theme();
        let c = th::color;
        let r = rows();
        let lay = layout();
        let any = self.keys.map.overrides().next().is_some();
        let reset_all = th::control_button_if("ajustes-atajos-todos", t, any)
            .px(th::px(t.space.s3))
            .when(any, |b| {
                b.on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| this.click_reset_all(cx)))
            })
            .child(th::text(div(), t.text.sm).child("Restablecer todos"));
        let head = div()
            .w_full()
            .max_w(th::px(t.widths.palette + t.widths.term_list))
            .mx_auto()
            .pb(th::px(t.space.s2))
            .flex()
            .flex_col()
            .gap(th::px(t.space.s1))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(th::px(t.space.s3))
                    .px(th::px(t.space.s1))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_baseline()
                            .gap(th::px(t.space.s3))
                            .child(
                                th::text(div(), t.text.lg)
                                    .text_color(c(t.fg.primary))
                                    .child("Atajos de teclado"),
                            )
                            .child(th::text(div(), t.text.sm).text_color(c(t.fg.muted)).child(
                                "Intro graba un atajo nuevo · Supr lo restablece · Esc cancela",
                            )),
                    )
                    .child(reset_all),
            )
            .into_any_element();
        let mut out = vec![head];
        let n_items = lay.len();
        for (pos, it) in lay.iter().enumerate() {
            let last = pos + 1 == n_items;
            match *it {
                Item::Header(scope) => {
                    let first = pos == 0;
                    out.push(
                        th::text(div(), t.text.sm)
                            .w_full()
                            .max_w(th::px(t.widths.palette + t.widths.term_list))
                            .mx_auto()
                            .px(th::px(t.space.s3))
                            .when(!first, |d| d.pt(th::px(t.space.s3)))
                            .pb(th::px(t.space.s1))
                            .text_color(c(t.fg.secondary))
                            .child(format!("Actúan: {}", scope.label()))
                            .into_any_element(),
                    );
                }
                Item::Row(i) => out.push(self.key_row(r[i], i, last, cx)),
            }
        }
        // separación con lo que haya debajo (la zona desplazable ya no lleva `gap`)
        out.push(div().h(th::px(t.space.s5)).into_any_element());
        out
    }

    /// Franja fija bajo la zona desplazable con el resultado de la última acción sobre los atajos (conflicto, reservado,
    /// aplicado, restablecido): siempre a la vista, aunque la fila quede en el borde de la lista. Con el foco en la lista
    /// ocupa su sitio aunque no haya mensaje, para que la zona visible no cambie de tamaño al aparecer y la fila seleccionada
    /// no quede tapada.
    pub(super) fn keys_footer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.keys.focus {
            return None;
        }
        let t = cx.theme();
        let m = self.keys.msg.clone();
        let fg = match &m {
            Some(m) if m.error => t.status.error,
            _ => t.status.ok,
        };
        let base = th::text(div(), t.text.md)
            .id("ajustes-atajos-mensaje")
            .flex_none()
            .px(th::px(t.space.s5))
            .py(th::px(t.space.s3))
            .border_t(th::px(t.borders.hairline))
            .border_color(th::color(t.border.subtle));
        Some(
            match m {
                Some(m) => base
                    .border_color(th::color(fg.fg))
                    .bg(th::color(fg.tint))
                    .text_color(th::color(fg.fg))
                    .child(m.text),
                None => base
                    .text_color(th::color(t.fg.muted))
                    .child("Elige un comando y pulsa Intro para grabar su atajo"),
            }
            .into_any_element(),
        )
    }

    fn key_row(
        &self,
        s: &'static Shortcut,
        i: usize,
        last: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = cx.theme();
        let c = th::color;
        let on = self.keys.focus && self.keys.sel == i;
        let rec = on && self.keys.recording;
        let changed = self.keys.map.is_overridden(s.id);
        let chord = self.keys.map.keys(s.id);
        let (chord_fg, chord_border) = if rec {
            (t.fg.primary, t.accent.base)
        } else if changed {
            (t.accent.base, t.accent.base)
        } else {
            (t.fg.secondary, t.control.border)
        };
        let pill = th::text(div(), t.text.base)
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .flex_none()
            .min_w(th::px(t.widths.card_min / 2.0))
            .h(th::px(t.heights.button))
            .px(th::px(t.space.s3))
            .rounded(th::px(t.radii.sm))
            .border(th::px(if rec {
                t.borders.marker
            } else {
                t.borders.hairline
            }))
            .border_color(c(chord_border))
            .bg(c(t.bg.base))
            .text_color(c(chord_fg))
            .font_family(crate::fonts::terminal_family())
            .child(if rec {
                "Pulsa el atajo…".to_string()
            } else {
                chord
            });
        let record = th::control_button(("atajo-grabar", i), t)
            .px(th::px(t.space.s3))
            .on_click(cx.listener(move |this, _e: &ClickEvent, _w, cx| {
                cx.stop_propagation();
                this.click_record(i, cx)
            }))
            .child(th::text(div(), t.text.sm).child(if rec {
                "Grabando…"
            } else {
                "Grabar atajo"
            }));
        let reset = th::control_button_if(("atajo-reset", i), t, changed)
            .px(th::px(t.space.s3))
            .when(changed, |b| {
                b.on_click(cx.listener(move |this, _e: &ClickEvent, _w, cx| {
                    cx.stop_propagation();
                    this.click_reset_row(i, cx)
                }))
            })
            .child(th::text(div(), t.text.sm).child("Restablecer"));
        let protected = shortcuts::is_protected(s.id);
        div()
            .id(("atajo-fila", i))
            .w_full()
            .max_w(th::px(t.widths.palette + t.widths.term_list))
            .mx_auto()
            .flex()
            .flex_col()
            .gap(th::px(t.space.s1))
            .px(th::px(t.space.s4))
            .py(th::px(t.space.s2))
            .border_b(th::px(t.borders.hairline))
            .border_color(c(t.border.subtle))
            .bg(c(if on { t.bg.raised } else { t.bg.surface }))
            .cursor_pointer()
            .when(on, |d| {
                d.shadow(vec![th::ring(c(t.focus), t.borders.marker)])
            })
            .when(!on, |d| d.hover(|s| s.bg(c(t.bg.raised))))
            .when(last, |d| d.rounded_b(th::px(t.radii.lg)))
            .on_click(cx.listener(move |this, _e: &ClickEvent, _w, cx| this.click_key_row(i, cx)))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(th::px(t.space.s3))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(th::px(t.space.s2))
                            .child(
                                th::text(div(), t.text.md)
                                    .min_w_0()
                                    .truncate()
                                    .text_color(c(t.fg.primary))
                                    .child(s.desc),
                            )
                            .when(protected, |d| {
                                d.child(widgets::chip(t, "Protegido", t.fg.secondary))
                            }),
                    )
                    .child(pill)
                    .child(record)
                    .child(reset),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    // sin `super::*`: el glob de `gpui` trae su atributo `test` y tapa al de la librería estándar
    use super::{layout, rows, Item, KeysModel, Outcome, Pressed};
    use agm_core::shortcuts::{self, KeyMap, Scope};

    fn p(mods: &str, key: &str) -> Pressed {
        Pressed {
            ctrl: mods.contains('c'),
            alt: mods.contains('a'),
            shift: mods.contains('s'),
            platform: mods.contains('w'),
            key: key.to_string(),
            key_char: None,
        }
    }

    fn model_en(id: &str) -> KeysModel {
        let mut m = KeysModel::new(KeyMap::new());
        m.sel = rows().iter().position(|s| s.id == id).unwrap();
        m
    }

    #[test]
    fn la_lista_son_los_reasignables_agrupados_por_ambito() {
        let r = rows();
        assert_eq!(r.len(), shortcuts::REASSIGNABLE.len());
        let lay = layout();
        let filas = lay.iter().filter(|i| matches!(i, Item::Row(_))).count();
        assert_eq!(filas, r.len());
        // cada ámbito aparece en una cabecera una sola vez
        let mut scopes: Vec<Scope> = lay
            .iter()
            .filter_map(|i| match i {
                Item::Header(s) => Some(*s),
                _ => None,
            })
            .collect();
        let n = scopes.len();
        scopes.dedup();
        assert_eq!(scopes.len(), n);
    }

    #[test]
    fn grabar_un_chord_libre_se_aplica_y_se_guarda() {
        let mut m = model_en("terminals.split_cols");
        m.begin_record();
        assert!(m.recording);
        let out = m.press(&p("cs", "y"));
        assert_eq!(
            out,
            Outcome::Applied(vec![("terminals.split_cols", Some("Ctrl+Shift+Y".into()))])
        );
        assert!(!m.recording);
        assert_eq!(m.map.keys("terminals.split_cols"), "Ctrl+Shift+Y");
        assert!(!m.msg.as_ref().unwrap().error);
    }

    #[test]
    fn conflicto_rechaza_con_el_nombre_del_comando_y_sigue_grabando() {
        let mut m = model_en("terminals.split_cols");
        m.begin_record();
        let out = m.press(&p("cs", "e"));
        assert_eq!(out, Outcome::Rejected);
        assert!(m.recording, "sigue grabando para probar otro");
        let msg = m.msg.clone().unwrap();
        assert!(msg.error);
        assert!(
            msg.text.contains("Dividir en filas con un shell nuevo"),
            "{}",
            msg.text
        );
        assert!(!m.map.is_overridden("terminals.split_cols"));
        // y un chord libre a continuación sí se acepta
        assert!(matches!(m.press(&p("cs", "y")), Outcome::Applied(_)));
    }

    #[test]
    fn nunca_reservados_ni_altgr() {
        let mut m = model_en("global.usage");
        m.begin_record();
        assert_eq!(m.press(&p("a", "f4")), Outcome::Rejected); // Alt+F4 reservado del sistema
        assert!(m.msg.as_ref().unwrap().text.contains("reservado"));
        // AltGr: Ctrl+Alt con un carácter producido
        let mut altgr = p("ca", "u");
        altgr.key_char = Some("ú".into());
        assert_eq!(m.press(&altgr), Outcome::Rejected);
        assert!(m.msg.as_ref().unwrap().text.contains("AltGr"));
        // Ctrl+Alt+letra sin carácter (teclado sin AltGr) tampoco: es el mismo chord de AltGr
        assert_eq!(m.press(&p("ca", "u")), Outcome::Rejected);
        // la tecla Windows
        assert_eq!(m.press(&p("w", "u")), Outcome::Rejected);
        assert!(m.recording);
        assert!(m.map.overrides().next().is_none());
    }

    #[test]
    fn esc_cancela_y_los_modificadores_solos_se_ignoran() {
        let mut m = model_en("global.usage");
        m.begin_record();
        assert_eq!(m.press(&p("c", "control")), Outcome::Ignored);
        assert_eq!(m.press(&p("s", "shift")), Outcome::Ignored);
        assert!(m.recording);
        assert_eq!(m.press(&p("", "escape")), Outcome::Cancelled);
        assert!(!m.recording);
        // sin grabar, las teclas no hacen nada
        assert_eq!(m.press(&p("cs", "y")), Outcome::Ignored);
    }

    #[test]
    fn restablecer_una_fila_y_todas() {
        let mut m = model_en("terminals.split_cols");
        m.begin_record();
        m.press(&p("cs", "y"));
        m.sel = rows().iter().position(|s| s.id == "global.usage").unwrap();
        m.begin_record();
        m.press(&p("cs", "g"));
        assert_eq!(m.map.overrides().count(), 2);
        let i = rows().iter().position(|s| s.id == "global.usage").unwrap();
        assert_eq!(m.reset_row(i), vec![("global.usage", None)]);
        assert_eq!(m.map.keys("global.usage"), "Ctrl+Shift+U");
        // ya por defecto: no hay nada que guardar
        assert!(m.reset_row(i).is_empty());
        assert_eq!(m.reset_all(), vec![("terminals.split_cols", None)]);
        assert_eq!(m.map, KeyMap::new());
    }

    #[test]
    fn volver_a_grabar_el_defecto_quita_la_clave() {
        let mut m = model_en("terminals.maximize");
        m.begin_record();
        m.press(&p("cs", "y"));
        m.begin_record();
        let out = m.press(&p("cs", "m"));
        assert_eq!(out, Outcome::Applied(vec![("terminals.maximize", None)]));
        assert!(m.map.overrides().next().is_none());
    }

    #[test]
    fn proteger_acceso_a_ajustes_y_paleta() {
        // se pueden mover pero siempre conservan un chord; «Restablecer» los devuelve
        for id in shortcuts::PROTECTED {
            let mut m = model_en(id);
            m.begin_record();
            assert_eq!(m.press(&p("", "escape")), Outcome::Cancelled);
            assert!(!m.map.keys(id).is_empty());
            assert!(rows().iter().any(|s| s.id == *id));
        }
    }
}
