//! Barra de desplazamiento estilo VS Code (story 69, FR-51, architecture §11.1, S150–S152, S148, S149).
//!
//! La geometría y el fundido son puros (`agm_core::scrollbar`); aquí va el `Element` de GPUI. Uso: el ÚLTIMO hijo de un
//! contenedor `relative()` que envuelve la lista; se coloca en absoluto ocupando el contenedor (no reserva ancho ni toca
//! el layout de la lista) y solo inserta un `Hitbox` con la franja del borde (`widths.scrollbar`, `scrollbar_hover` con el
//! ratón encima). Sin desbordamiento no pinta ni captura nada.
//!
//! - Lee las métricas en `prepaint`, que corre después del layout de la lista hermana (no va un fotograma por detrás).
//! - Clic izquierdo en el pulgar = arrastre con desfase de agarre; en el canal = paginar hacia el punto (Mayús = saltar
//!   al punto y seguir arrastrando). `stop_propagation` + `prevent_default`: ni selección, ni `DragRow`, ni foco.
//! - Durante el arrastre, `MouseMove`/`MouseUp` en fase Capture (sigue fuera de la vista y de la ventana: gpui hace
//!   `SetCapture` al pulsar). No usa `on_drag` de GPUI (no crea `active_drag`). Nunca llama a `focus`.
//! - Mientras hay un arrastre de GPUI en curso (archivo del árbol, archivos del Explorador) o una pulsación que empezó
//!   fuera de la franja dentro de la vista (selección de texto del editor, story 70), la franja no bloquea: el soltar,
//!   el resalte y la selección llegan a la fila de debajo, sin ensanchar la barra ni cambiar el cursor.
//! - Fundido: `Full` con el ratón en la vista, al cambiar el desplazamiento o al arrastrar; una única espera coalescida
//!   (`motion.fade_delay_ms`) lo devuelve a `Dim`, con transición `Motion` (≤ 150 ms; 0 con «reducir animaciones»). En
//!   reposo: ni temporizadores, ni fotogramas pedidos.
use crate::motion::{self, Motion};
use crate::theme::{self as th, ActiveTheme};
use agm_core::scrollbar::{self as geo, Fade, Metrics, Vis};
use gpui::*;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// De dónde salen las métricas y a dónde va el desplazamiento.
pub trait ScrollSource: 'static {
    fn metrics(&self, axis: Axis) -> Option<Metrics>;
    fn scroll_to(&self, axis: Axis, offset: f32);
    /// Empieza un arrastre del pulgar: los `scroll_to` siguientes son movimientos hasta [`drag_end`](Self::drag_end) (story
    /// 72: la terminal agrupa las órdenes a tmux y decide al soltar). Por defecto, nada.
    fn drag_start(&self, _axis: Axis) {}
    /// Termina el arrastre (soltar, o se perdió el soltar). Por defecto, nada.
    fn drag_end(&self, _axis: Axis) {}
    /// Fuente cuyo contenido crece por el final (terminal): si la vista estaba y sigue al fondo, el historial nuevo NO
    /// cuenta como desplazamiento (la barra no se enciende con salida continua; story 89, FR-73 P6). Por defecto, no.
    fn follows_tail(&self) -> bool {
        false
    }
}

fn along(p: Point<Pixels>, axis: Axis) -> f32 {
    f32::from(match axis {
        Axis::Vertical => p.y,
        Axis::Horizontal => p.x,
    })
}

fn len_along(s: Size<Pixels>, axis: Axis) -> f32 {
    f32::from(match axis {
        Axis::Vertical => s.height,
        Axis::Horizontal => s.width,
    })
}

fn with_along(mut p: Point<Pixels>, axis: Axis, v: f32) -> Point<Pixels> {
    match axis {
        Axis::Vertical => p.y = px(v),
        Axis::Horizontal => p.x = px(v),
    }
    p
}

/// `uniform_list` (árbol, visor): `content` = filas × alto de fila (lo calcula la lista al pintarse), `viewport` = alto
/// visible, `offset = -offset.y`; desplazar = `set_offset` del manejador base (la propia lista acota al pintar).
impl ScrollSource for UniformListScrollHandle {
    fn metrics(&self, axis: Axis) -> Option<Metrics> {
        let st = self.0.borrow();
        let sz = st.last_item_size?;
        Some(Metrics {
            content: len_along(sz.contents, axis),
            viewport: len_along(sz.item, axis),
            offset: -along(st.base_handle.offset(), axis),
        })
    }
    fn scroll_to(&self, axis: Axis, offset: f32) {
        let st = self.0.borrow();
        let o = st.base_handle.offset();
        st.base_handle.set_offset(with_along(o, axis, -offset));
    }
}

/// `div().overflow_y_scroll().track_scroll(..)` (uso de IA, Panel; story 70).
impl ScrollSource for ScrollHandle {
    fn metrics(&self, axis: Axis) -> Option<Metrics> {
        let vp = len_along(self.bounds().size, axis);
        if vp <= 0.0 {
            return None;
        }
        Some(Metrics {
            content: vp + along(self.max_offset(), axis),
            viewport: vp,
            offset: -along(self.offset(), axis),
        })
    }
    fn scroll_to(&self, axis: Axis, offset: f32) {
        let o = self.offset();
        self.set_offset(with_along(o, axis, -offset));
    }
}

/// Estado de una barra que vive en la vista (se clona barato: el `Element` se recrea en cada `render`).
#[derive(Clone)]
pub struct ScrollbarState(Rc<RefCell<Inner>>);

struct Inner {
    fade: Fade,
    /// 0 = tenue, 1 = plena.
    level: Motion,
    /// Arrastre en curso: desfase entre el punto agarrado y el inicio del pulgar (px).
    grab: Option<f32>,
    /// Ratón sobre la franja (se ensancha y muestra el canal).
    bar_hover: bool,
    /// Último desplazamiento visto en `prepaint` (detecta rueda, teclado, revelar…).
    last_offset: Option<f32>,
    /// La vista estaba al fondo en el último pintado (solo importa a las fuentes que `follows_tail`).
    last_at_bottom: bool,
    /// Botón izquierdo pulsado fuera de la franja pero dentro de la vista (p. ej. seleccionando texto): hasta soltar,
    /// la franja deja pasar el ratón a lo de debajo (story 70, FR-53 AC3).
    foreign_press: bool,
}

impl ScrollbarState {
    pub fn new(cx: &App) -> Self {
        let t = cx.theme();
        ScrollbarState(Rc::new(RefCell::new(Inner {
            fade: Fade::new(Duration::from_millis(t.motion.fade_delay_ms as u64)),
            level: Motion::new(0.0, t.motion.ease_out),
            grab: None,
            bar_hover: false,
            last_offset: None,
            last_at_bottom: false,
            foreign_press: false,
        })))
    }
}

impl Inner {
    /// Ajusta el destino del fundido para `now` y dice si hay que pedir otro fotograma (solo mientras anima).
    fn settle(&mut self, now: Instant, overflow: bool, ms: u32) -> (Vis, bool) {
        let vis = self.fade.vis(now, overflow);
        let to = if vis == Vis::Full { 1.0 } else { 0.0 };
        if (self.level.target() - to).abs() > f32::EPSILON {
            self.level.retarget(to, now, ms);
        }
        (vis, self.level.active(now))
    }

    /// Nota el desplazamiento visto al pintar: si cambió, la barra se muestra plena (y hay que armar la espera).
    #[cfg(test)]
    fn see_offset(&mut self, offset: Option<f32>, now: Instant) -> bool {
        self.see_metrics(offset.map(|o| (o, false)), false, now)
    }

    /// Como `see_offset`, con `(offset, al_fondo)`: si `tail` y estaba y sigue al fondo, el cambio es historial nuevo y no
    /// enciende la barra ni reinicia el fundido (FR-73 P6, histéresis: solo cuentan gestos, hover y arrastre).
    fn see_metrics(&mut self, cur: Option<(f32, bool)>, tail: bool, now: Instant) -> bool {
        let offset = cur.map(|c| c.0);
        let at_bottom = cur.is_some_and(|c| c.1);
        let grew = tail && self.last_at_bottom && at_bottom;
        let moved = !grew
            && matches!((self.last_offset, offset), (Some(a), Some(b)) if (a - b).abs() > 0.5);
        self.last_offset = offset;
        self.last_at_bottom = at_bottom;
        if moved {
            self.fade.poke(now);
        }
        moved
    }
}

/// Lanza LA espera de fundido si hace falta (disparo único coalescido, patrón `arm_mode_probe`): duerme hasta que pasa
/// `fade_delay_ms` sin actividad, repinta la vista una vez y muere.
fn schedule(state: &ScrollbarState, view: EntityId, cx: &mut App) {
    let Some(first) = state.0.borrow_mut().fade.arm(Instant::now()) else {
        return;
    };
    let st = state.clone();
    cx.spawn(async move |cx| {
        let mut wait = first;
        loop {
            cx.background_executor().timer(wait).await;
            let next = st.0.borrow_mut().fade.fire(Instant::now());
            match next {
                Some(d) => wait = d,
                None => break,
            }
        }
        cx.update(|cx| cx.notify(view));
    })
    .detach();
}

/// Crea la barra para `source` (último hijo de un contenedor `relative()`).
pub fn scrollbar(
    state: &ScrollbarState,
    source: impl ScrollSource,
    axis: Axis,
) -> ScrollbarElement {
    ScrollbarElement {
        state: state.clone(),
        source: Rc::new(source),
        axis,
    }
}

pub struct ScrollbarElement {
    state: ScrollbarState,
    source: Rc<dyn ScrollSource>,
    axis: Axis,
}

impl IntoElement for ScrollbarElement {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

/// Lo que `prepaint` deja a `paint` cuando hay barra.
pub struct Frame {
    hitbox: Hitbox,
    strip: Bounds<Pixels>,
    thumb: Bounds<Pixels>,
    track: f32,
    min_thumb: f32,
    animating: bool,
    vis: Vis,
}

impl ScrollbarElement {
    /// Franja del borde (derecho en vertical, inferior en horizontal) de grosor `w`.
    fn strip(&self, b: Bounds<Pixels>, w: f32) -> Bounds<Pixels> {
        match self.axis {
            Axis::Vertical => Bounds::new(
                point(b.right() - px(w), b.top()),
                size(px(w), b.size.height),
            ),
            Axis::Horizontal => Bounds::new(
                point(b.left(), b.bottom() - px(w)),
                size(b.size.width, px(w)),
            ),
        }
    }
}

impl Element for ScrollbarElement {
    type RequestLayoutState = ();
    type PrepaintState = Option<Frame>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _iid: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        // Superpuesta sobre todo el contenedor: no ocupa sitio en el flujo (sin hueco ni reajuste de columnas).
        let mut style = Style {
            position: Position::Absolute,
            ..Default::default()
        };
        style.inset = Edges {
            top: Pixels::ZERO.into(),
            right: Pixels::ZERO.into(),
            bottom: Pixels::ZERO.into(),
            left: Pixels::ZERO.into(),
        };
        (window.request_layout(style, None, cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _iid: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _rl: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Frame> {
        let t = cx.theme();
        let (w_rest, w_hover, min_thumb, ms) = (
            t.widths.scrollbar,
            t.widths.scrollbar_hover,
            t.heights.scrollbar_thumb_min,
            t.motion.base_ms,
        );
        let now = Instant::now();
        let m = self.source.metrics(self.axis).filter(|m| m.overflows());
        let view = window.current_view();
        let (vis, animating, wide, foreign) = {
            let mut s = self.state.0.borrow_mut();
            let cur = m.map(|m| (m.offset, m.offset >= m.max_offset() - 0.5));
            if s.see_metrics(cur, self.source.follows_tail(), now) {
                drop(s);
                schedule(&self.state, view, cx);
                s = self.state.0.borrow_mut();
            }
            let (vis, animating) = s.settle(now, m.is_some(), ms);
            (
                vis,
                animating,
                s.bar_hover || s.grab.is_some(),
                s.foreign_press,
            )
        };
        let m = m?;
        let strip = self.strip(bounds, if wide { w_hover } else { w_rest });
        let track = len_along(strip.size, self.axis);
        let th_ = geo::thumb(&m, track, min_thumb)?;
        let thumb = match self.axis {
            Axis::Vertical => Bounds::new(
                point(strip.left(), strip.top() + px(th_.start)),
                size(strip.size.width, px(th_.len)),
            ),
            Axis::Horizontal => Bounds::new(
                point(strip.left() + px(th_.start), strip.top()),
                size(px(th_.len), strip.size.height),
            ),
        };
        // Con un arrastre de GPUI en curso (archivo) o una selección que empezó fuera de la franja, la franja no tapa a la
        // fila de debajo; si no, bloquea hover y clics de lo que hay detrás pero deja pasar la rueda a la lista.
        let behavior = if cx.has_active_drag() || foreign {
            HitboxBehavior::Normal
        } else {
            HitboxBehavior::BlockMouseExceptScroll
        };
        let hitbox = window.insert_hitbox(strip, behavior);
        Some(Frame {
            hitbox,
            strip,
            thumb,
            track,
            min_thumb,
            animating,
            vis,
        })
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _iid: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _rl: &mut (),
        frame: &mut Option<Frame>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(f) = frame.take() else { return };
        let t = cx.theme();
        let view = window.current_view();
        let (axis, state, source) = (self.axis, self.state.clone(), self.source.clone());
        let (level, grab, bar_hover, foreign) = {
            let s = state.0.borrow();
            (
                s.level.value(Instant::now()),
                s.grab,
                s.bar_hover,
                s.foreign_press,
            )
        };
        if f.animating {
            motion::next_frame(window);
        }
        // Pintado: canal con el ratón encima o arrastrando; pulgar mezclado entre tenue y pleno (o activo al arrastrar).
        if bar_hover || grab.is_some() {
            window.paint_quad(fill(f.strip, th::color(t.scrollbar_track)));
        }
        let color = if grab.is_some() {
            th::color(t.scrollbar_active)
        } else if f.vis == Vis::Full || level > 0.0 {
            motion::mix(th::color(t.scrollbar), th::color(t.scrollbar_hover), level)
        } else {
            th::color(t.scrollbar)
        };
        window.paint_quad(fill(f.thumb, color).corner_radii(px(t.radii.thumb)));
        if !foreign {
            // durante una selección que pasa por la franja se conserva el cursor de lo de debajo (IBeam del editor)
            window.set_cursor_style(CursorStyle::Arrow, &f.hitbox);
        }

        // Hover del contenedor y de la franja: solo actúa en las transiciones (moverse dentro no repinta).
        let hover_zone = self.strip(bounds, t.widths.scrollbar_hover);
        {
            let state = state.clone();
            window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _w, cx| {
                if phase != DispatchPhase::Bubble {
                    return;
                }
                let now = Instant::now();
                let inside = bounds.contains(&ev.position);
                let mut s = state.0.borrow_mut();
                if s.foreign_press && ev.pressed_button != Some(MouseButton::Left) {
                    // se perdió el soltar de la selección (fuera de la ventana): la franja vuelve a capturar
                    s.foreign_press = false;
                    drop(s);
                    cx.notify(view);
                    s = state.0.borrow_mut();
                }
                // Histéresis: entra por la franja estrecha y sale por la ancha (nunca mientras se selecciona por debajo).
                let on_bar = inside
                    && !s.foreign_press
                    && if s.bar_hover {
                        hover_zone.contains(&ev.position)
                    } else {
                        f.strip.contains(&ev.position)
                    };
                let changed = s.fade.hover() != inside || s.bar_hover != on_bar;
                if !changed {
                    return;
                }
                s.fade.set_hover(inside, now);
                s.bar_hover = on_bar;
                drop(s);
                schedule(&state, view, cx);
                cx.notify(view);
            });
        }
        {
            let state = state.clone();
            window.on_mouse_event(move |_ev: &MouseExitEvent, _phase, _w, cx| {
                let mut s = state.0.borrow_mut();
                if s.fade.hover() || s.bar_hover {
                    s.fade.set_hover(false, Instant::now());
                    s.bar_hover = false;
                    drop(s);
                    schedule(&state, view, cx);
                    cx.notify(view);
                }
            });
        }

        // Pulsación que empieza en la vista FUERA de la franja (selección de texto): hasta soltar, la franja no tapa. Se
        // anota en Capture (antes de que nadie pare la propagación) y se repinta solo en el cambio.
        {
            let (state, hitbox) = (state.clone(), f.hitbox.clone());
            window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture
                    || ev.button != MouseButton::Left
                    || !bounds.contains(&ev.position)
                    || hitbox.is_hovered(window)
                {
                    return;
                }
                let mut s = state.0.borrow_mut();
                if !s.foreign_press {
                    s.foreign_press = true;
                    s.bar_hover = false;
                    drop(s);
                    cx.notify(view);
                }
            });
        }
        if foreign {
            let state = state.clone();
            window.on_mouse_event(move |ev: &MouseUpEvent, phase, _w, cx| {
                if phase == DispatchPhase::Capture && ev.button == MouseButton::Left {
                    state.0.borrow_mut().foreign_press = false;
                    cx.notify(view);
                }
            });
        }

        // Pulsar en la franja: arrastre del pulgar o paginado del canal. Nada llega a lo que hay debajo (ni foco).
        {
            let (state, source, hitbox) = (state.clone(), source.clone(), f.hitbox.clone());
            let (origin, track, min_thumb) = (along(f.strip.origin, axis), f.track, f.min_thumb);
            window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble
                    || ev.button != MouseButton::Left
                    || !hitbox.is_hovered(window)
                    || state.0.borrow().foreign_press
                {
                    return;
                }
                cx.stop_propagation();
                window.prevent_default();
                let Some(m) = source.metrics(axis).filter(|m| m.overflows()) else {
                    return;
                };
                let Some(th_) = geo::thumb(&m, track, min_thumb) else {
                    return;
                };
                let p = along(ev.position, axis) - origin;
                let now = Instant::now();
                let mut s = state.0.borrow_mut();
                if th_.contains(p) {
                    source.drag_start(axis);
                    s.grab = Some(p - th_.start);
                    s.fade.set_drag(true, now);
                } else if ev.modifiers.shift {
                    source.drag_start(axis);
                    source.scroll_to(axis, geo::jump_to(&m, track, min_thumb, p));
                    s.grab = Some(th_.len / 2.0);
                    s.fade.set_drag(true, now);
                } else {
                    source.scroll_to(axis, geo::page_toward(&m, track, min_thumb, p));
                    s.fade.poke(now);
                }
                drop(s);
                schedule(&state, view, cx);
                cx.notify(view);
            });
        }

        // Arrastre en curso: fase Capture para todo el ratón de la ventana hasta soltar.
        if let Some(grab) = grab {
            let (origin, track, min_thumb) = (along(f.strip.origin, axis), f.track, f.min_thumb);
            let end = {
                let (state, source) = (state.clone(), source.clone());
                // Al soltar se recalcula el hover desde ese punto: durante el arrastre la fase Capture se comió los
                // movimientos y, si se suelta fuera de la ventana, no llegará otro que lo corrija.
                move |cx: &mut App, pos: Point<Pixels>| {
                    source.drag_end(axis);
                    let now = Instant::now();
                    let mut s = state.0.borrow_mut();
                    s.grab = None;
                    s.fade.set_drag(false, now);
                    let inside = bounds.contains(&pos);
                    s.fade.set_hover(inside, now);
                    s.bar_hover = inside && hover_zone.contains(&pos);
                    drop(s);
                    schedule(&state, view, cx);
                    cx.notify(view);
                }
            };
            let end2 = end.clone();
            let src = source.clone();
            window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _w, cx| {
                if phase != DispatchPhase::Capture {
                    return;
                }
                cx.stop_propagation();
                if ev.pressed_button != Some(MouseButton::Left) {
                    // Se perdió el soltar (otra ventana se llevó el ratón): el arrastre termina aquí.
                    end(cx, ev.position);
                    return;
                }
                let Some(m) = src.metrics(axis).filter(|m| m.overflows()) else {
                    return;
                };
                let to = geo::offset_for_thumb(
                    &m,
                    track,
                    min_thumb,
                    along(ev.position, axis) - origin - grab,
                );
                if (to - m.offset).abs() > f32::EPSILON {
                    src.scroll_to(axis, to);
                    cx.notify(view);
                }
            });
            window.on_mouse_event(move |ev: &MouseUpEvent, phase, _w, cx| {
                if phase == DispatchPhase::Capture && ev.button == MouseButton::Left {
                    cx.stop_propagation();
                    end2(cx, ev.position);
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    // Sin `use super::*`: el glob traería `gpui::test` y taparía `#[test]`.
    use super::{Fade, Inner, Motion, ScrollSource, Vis};
    use gpui::{px, size, Axis, ItemSize, ScrollHandle, UniformListScrollHandle};
    use std::time::{Duration, Instant};

    fn inner() -> Inner {
        Inner {
            fade: Fade::new(Duration::from_millis(1000)),
            level: Motion::new(0.0, (0.0, 0.0, 0.2, 1.0)),
            grab: None,
            bar_hover: false,
            last_offset: None,
            last_at_bottom: false,
            foreign_press: false,
        }
    }

    /// S148/R41: en reposo (tenue u oculta) no se pide ningún fotograma ni queda espera viva; tras un desplazamiento hay
    /// UNA espera, unos pocos fotogramas de transición (≤ 150 ms) y vuelve a cero.
    /// FR-73 P6: con salida continua estando al fondo (el offset crece con el historial) la barra no se enciende; si se
    /// despega del fondo (gesto) o vuelve a él, sí.
    #[test]
    fn historial_nuevo_al_fondo_no_enciende_la_barra() {
        let t0 = Instant::now();
        let mut s = inner();
        // al fondo: offset == max
        assert!(!s.see_metrics(Some((100.0, true)), true, t0));
        for i in 1..200u32 {
            let now = t0 + Duration::from_millis(i as u64 * 16);
            let o = 100.0 + i as f32;
            assert!(!s.see_metrics(Some((o, true)), true, now), "frame {i}");
            assert_eq!(s.fade.vis(now, true), Vis::Dim);
            assert_eq!(s.fade.arm(now), None, "sin espera armada");
        }
        // el usuario sube con la rueda: deja de estar al fondo, plena
        let t1 = t0 + Duration::from_secs(5);
        assert!(s.see_metrics(Some((250.0, false)), true, t1));
        assert_eq!(s.fade.vis(t1, true), Vis::Full);
        // sin la opción de seguir cola (listas), el crecimiento sí cuenta
        let mut l = inner();
        l.see_metrics(Some((100.0, true)), false, t0);
        assert!(l.see_metrics(Some((101.0, true)), false, t0));
    }

    #[test]
    fn en_reposo_cero_fotogramas_y_cero_temporizadores() {
        agm_core::motion::set_reduce(false);
        let t0 = Instant::now();
        let mut s = inner();
        // primer pintado: sin marca previa no cuenta como desplazamiento
        assert!(!s.see_offset(Some(0.0), t0));
        for i in 0..100 {
            let now = t0 + Duration::from_millis(i * 16);
            assert!(!s.see_offset(Some(0.0), now));
            let (vis, frame) = s.settle(now, true, 150);
            assert_eq!(vis, Vis::Dim);
            assert!(!frame, "reposo sin fotogramas");
            assert_eq!(s.fade.arm(now), None, "reposo sin temporizador");
        }
        let (vis, frame) = s.settle(t0, false, 150);
        assert_eq!((vis, frame), (Vis::Hidden, false), "oculta sin fotogramas");

        // desplazamiento: plena con transición acotada y una sola espera
        let t1 = t0 + Duration::from_secs(10);
        assert!(s.see_offset(Some(120.0), t1));
        assert!(s.fade.arm(t1).is_some());
        assert!(s.fade.arm(t1).is_none());
        let (vis, frame) = s.settle(t1, true, 150);
        assert_eq!(vis, Vis::Full);
        assert!(frame);
        assert!(
            !s.settle(t1 + Duration::from_millis(150), true, 150).1,
            "la transición termina en ≤ 150 ms"
        );
        // la espera despierta tras el retardo y muere; la vuelta a tenue anima ≤ 150 ms y se queda quieta
        let t2 = t1 + Duration::from_millis(1000);
        assert_eq!(s.fade.fire(t2), None);
        assert!(!s.fade.armed());
        let (vis, frame) = s.settle(t2, true, 150);
        assert_eq!(vis, Vis::Dim);
        assert!(frame);
        let t3 = t2 + Duration::from_millis(150);
        assert!(!s.settle(t3, true, 150).1);
        for i in 0..100 {
            let now = t3 + Duration::from_millis(i * 16);
            assert!(!s.settle(now, true, 150).1);
            assert_eq!(s.fade.arm(now), None);
        }
    }

    #[test]
    fn con_reducir_animaciones_no_hay_transicion() {
        let t0 = Instant::now();
        let mut s = inner();
        s.see_offset(Some(0.0), t0);
        s.see_offset(Some(50.0), t0);
        // retarget con 0 ms (lo que da `effective_ms` con reducir) -> salta sin fotogramas
        let (vis, frame) = s.settle(t0, true, 0);
        assert_eq!(vis, Vis::Full);
        assert!(!frame);
        assert_eq!(s.level.value(t0), 1.0);
    }

    #[test]
    fn fuentes_convierten_desplazamiento() {
        let h = ScrollHandle::new();
        // sin layout: sin métricas
        assert!(h.metrics(Axis::Vertical).is_none());
        let u = UniformListScrollHandle::new();
        assert!(u.metrics(Axis::Vertical).is_none());
        u.0.borrow_mut().last_item_size = Some(ItemSize {
            item: size(px(100.0), px(200.0)),
            contents: size(px(100.0), px(1000.0)),
        });
        u.scroll_to(Axis::Vertical, 300.0);
        let m = u.metrics(Axis::Vertical).unwrap();
        assert_eq!((m.content, m.viewport, m.offset), (1000.0, 200.0, 300.0));
        assert_eq!(
            f32::from(u.0.borrow().base_handle.offset().y),
            -300.0,
            "offset de gpui negativo"
        );
    }
}
