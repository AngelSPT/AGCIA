//! Pantalla ADB bajo demanda. Un único worker captura y envía entradas en serie.
use super::*;
use agm_mobile::screen::{self, Input};
use std::{cell::Cell, collections::VecDeque, rc::Rc, time::Duration};

const PERIOD: Duration = Duration::from_millis(333);
const QUEUE_LIMIT: usize = 24;

#[derive(Default)]
pub(super) struct Mirror {
    serial: Option<String>,
    stop: Option<Arc<AtomicBool>>,
    task: Option<Task<()>>,
    frame: Option<Arc<RenderImage>>,
    dimensions: (u32, u32),
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    visible: Rc<Cell<Option<bool>>>,
    window: Rc<Cell<Option<AnyWindowHandle>>>,
    down: Option<(u32, u32)>,
    keyboard: bool,
    height: u16,
    queue: VecDeque<Input>,
    error: Option<String>,
}

impl Mirror {
    pub(super) fn active(&self) -> bool {
        self.serial.is_some()
    }

    pub(super) fn release(&mut self, cx: &mut App) {
        if let Some(image) = self.frame.take() {
            cx.defer(move |cx| cx.drop_image(image, None));
        }
        *self = Self::default();
    }

    fn push(&mut self, input: Input) {
        if self.active() && self.error.is_none() && self.queue.len() < QUEUE_LIMIT {
            self.queue.push_back(input);
        }
    }
}

impl Drop for Mirror {
    fn drop(&mut self) {
        if let Some(stop) = &self.stop {
            stop.store(true, Ordering::Release);
        }
        // Dropping Task cancels the UI continuation. A bounded ADB call already
        // in flight can finish, but can never publish into the new selection.
        self.task.take();
    }
}

fn emulator(serial: &str) -> bool {
    serial
        .strip_prefix("emulator-")
        .is_some_and(|port| !port.is_empty() && port.bytes().all(|c| c.is_ascii_digit()))
}

/// Uses the actual painted rectangle, so margins and resize never shift taps.
fn coordinate(
    bounds: Bounds<Pixels>,
    at: Point<Pixels>,
    dimensions: (u32, u32),
) -> Option<(u32, u32)> {
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let (x, y) = (
        f32::from(at.x - bounds.origin.x),
        f32::from(at.y - bounds.origin.y),
    );
    if w <= 0.
        || h <= 0.
        || x < 0.
        || y < 0.
        || x >= w
        || y >= h
        || dimensions.0 == 0
        || dimensions.1 == 0
    {
        return None;
    }
    Some((
        (x / w * dimensions.0 as f32) as u32,
        (y / h * dimensions.1 as f32) as u32,
    ))
}

fn key_input(key: &Keystroke) -> Option<Input> {
    let m = key.modifiers;
    if m.control || m.alt || m.platform || m.function {
        return None;
    }
    let code = match key.key.as_str() {
        "enter" => 66,
        "backspace" => 67,
        "delete" => 112,
        "left" => 21,
        "right" => 22,
        "up" => 19,
        "down" => 20,
        "tab" => 61,
        "home" => 3,
        "escape" => 4,
        "space" => return Some(Input::Text(" ".into())),
        _ => {
            return key
                .key_char
                .as_ref()
                .filter(|s| {
                    !s.is_empty()
                        && s.bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b" ._@,+-:/".contains(&b))
                })
                .map(|s| Input::Text(s.clone()))
        }
    };
    Some(Input::Key(code))
}

fn decode(bytes: Vec<u8>) -> Result<(Arc<RenderImage>, (u32, u32)), String> {
    use image::ImageDecoder;
    let decoder = image::codecs::png::PngDecoder::new(std::io::Cursor::new(bytes))
        .map_err(|e| e.to_string())?;
    let dimensions = decoder.dimensions();
    if dimensions.0 == 0
        || dimensions.1 == 0
        || dimensions.0 > 4096
        || dimensions.1 > 4096
        || decoder.total_bytes() > 64 * 1024 * 1024
    {
        return Err("La pantalla supera el límite de resolución (4096 px / 64 MiB).".into());
    }
    let decoded = image::DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
    let mut rgba = if dimensions.0 > 1280 || dimensions.1 > 1280 {
        decoded.thumbnail(1280, 1280).into_rgba8()
    } else {
        decoded.into_rgba8()
    };
    for pixel in rgba.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Ok((
        Arc::new(RenderImage::new(vec![image::Frame::new(rgba)])),
        dimensions,
    ))
}

impl WorkspaceView {
    pub(super) fn show_mirror(&mut self, cx: &mut Context<Self>) {
        self.check_android_project(cx);
        let Some(panel) = self.android.panel.as_mut() else {
            return;
        };
        if panel.mirror.active() {
            panel.mirror.release(cx);
            cx.notify();
            return;
        }
        let Some(serial) = panel.serial.clone().filter(|s| emulator(s)) else {
            return;
        };
        let Some(project) = panel.project.clone() else {
            return;
        };
        let stop = Arc::new(AtomicBool::new(false));
        panel.mirror.serial = Some(serial.clone());
        panel.mirror.stop = Some(stop.clone());
        panel.mirror.task = Some(cx.spawn(async move |this, cx| {
            loop {
                if stop.load(Ordering::Acquire) {
                    break;
                }
                let pending = this.update(cx, |this, _| {
                    let panel = this.android.panel.as_mut()?;
                    if panel.serial.as_deref() != Some(&serial)
                        || !panel
                            .project
                            .as_ref()
                            .is_some_and(|p| Arc::ptr_eq(p, &project))
                        || !panel
                            .mirror
                            .stop
                            .as_ref()
                            .is_some_and(|s| Arc::ptr_eq(s, &stop))
                    {
                        return None;
                    }
                    // Confirmation temporarily hides the surface: no captures.
                    Some((
                        panel.confirmation.is_none() && panel.mirror.visible.get().unwrap_or(true),
                        panel.mirror.queue.drain(..).collect::<Vec<_>>(),
                        panel.mirror.window.get(),
                    ))
                });
                let Ok(Some((visible, inputs, window))) = pending else {
                    break;
                };
                let visible = visible
                    && window.is_none_or(|handle| {
                        cx.update_window(handle, |_, window, _| window.is_visible())
                            .unwrap_or(false)
                    });
                if visible {
                    let (root, destination, cancelled) =
                        (project.root.clone(), serial.clone(), stop.clone());
                    let result = cx
                        .background_executor()
                        .spawn(async move {
                            agm_core::diag::catch_task(|| {
                                for input in inputs {
                                    if cancelled.load(Ordering::Acquire) {
                                        return Err("Vista cerrada".into());
                                    }
                                    screen::send(&root, &destination, input)?;
                                }
                                if cancelled.load(Ordering::Acquire) {
                                    return Err("Vista cerrada".into());
                                }
                                decode(screen::capture(&root, &destination)?)
                            })
                        })
                        .await;
                    if stop.load(Ordering::Acquire) {
                        break;
                    }
                    let keep = this.update(cx, |this, cx| {
                        let Some(panel) = this.android.panel.as_mut() else {
                            return false;
                        };
                        let m = &mut panel.mirror;
                        if panel.serial.as_deref() != Some(&serial)
                            || !m.stop.as_ref().is_some_and(|s| Arc::ptr_eq(s, &stop))
                        {
                            return false;
                        }
                        match result.and_then(|result| result) {
                            Ok((image, dimensions)) => {
                                if let Some(old) = m.frame.replace(image) {
                                    cx.defer(move |cx| cx.drop_image(old, None));
                                }
                                m.dimensions = dimensions;
                            }
                            Err(error) => {
                                m.error = Some(error);
                                m.keyboard = false;
                                m.queue.clear();
                            }
                        }
                        cx.notify();
                        m.error.is_none()
                    });
                    if !matches!(keep, Ok(true)) {
                        break;
                    }
                }
                cx.background_executor().timer(PERIOD).await;
            }
        }));
        cx.notify();
    }

    pub(in crate::tabs) fn mirror_key(&mut self, key: &Keystroke, cx: &mut Context<Self>) -> bool {
        let Some(m) = self
            .android
            .panel
            .as_mut()
            .map(|p| &mut p.mirror)
            .filter(|m| m.active() && m.keyboard)
        else {
            return false;
        };
        // Every key is consumed while explicitly enabled, including unsupported
        // shortcuts: none may reach the underlying editor or terminal.
        if key.key == "escape" && key.modifiers.shift {
            m.keyboard = false;
            cx.notify();
        } else if m.visible.get() != Some(false) {
            if let Some(input) = key_input(key) {
                m.push(input);
            }
        }
        true
    }

    pub(super) fn mirror_view(&self, cx: &mut Context<Self>) -> Div {
        let t = cx.theme();
        let Some(panel) = self.android.panel.as_ref() else {
            return div();
        };
        let m = &panel.mirror;
        let enabled = panel.serial.as_deref().is_some_and(emulator) && panel.project.is_some();
        let mut view = div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(t.space.s2))
            .on_mouse_down_out(cx.listener(|this, _: &MouseDownEvent, _, cx| {
                if let Some(panel) = this.android.panel.as_mut() {
                    panel.mirror.keyboard = false;
                    panel.mirror.down = None;
                }
                cx.notify();
            }))
            .child(
                th::control_button_if("android-mirror-toggle", t, enabled)
                    .px(px(t.space.s3))
                    .child(if m.active() {
                        "Ocultar pantalla incrustada"
                    } else {
                        "Ver pantalla del emulador"
                    })
                    .when(enabled, |b| {
                        b.on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.show_mirror(cx)))
                    }),
            );
        if !m.active() {
            return view;
        }
        view = view.child(format!(
            "{} · captura limitada a 3 FPS · arrastra para deslizar",
            m.serial.as_deref().unwrap_or_default()
        ));
        if let Some(error) = &m.error {
            return view.child(
                div()
                    .text_color(th::color(t.status.error.fg))
                    .child(format!(
                        "Pantalla detenida: {error}. Oculta y vuelve a abrir para reintentar."
                    )),
            );
        }
        let mut controls = div().flex().flex_wrap().gap(px(t.space.s2));
        for (id, label, code) in [
            ("mirror-back", "Atrás", 4),
            ("mirror-home", "Inicio", 3),
            ("mirror-recent", "Recientes", 187),
        ] {
            controls = controls.child(
                th::control_button(id, t)
                    .px(px(t.space.s3))
                    .child(label)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, _| {
                        if let Some(panel) = this.android.panel.as_mut() {
                            panel.mirror.push(Input::Key(code));
                        }
                    })),
            );
        }
        controls = controls.child(
            th::control_button("mirror-keyboard", t)
                .px(px(t.space.s3))
                .child(if m.keyboard {
                    "Teclado activo · Mayús+Esc para salir"
                } else {
                    "Activar teclado básico"
                })
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    if let Some(panel) = this.android.panel.as_mut() {
                        panel.mirror.keyboard = !panel.mirror.keyboard;
                    }
                    window.focus(&this.focus, cx);
                    cx.notify();
                })),
        );
        for (id, label, delta) in [
            ("mirror-smaller", "Reducir", -80i32),
            ("mirror-larger", "Ampliar", 80),
        ] {
            controls = controls.child(
                th::control_button(id, t)
                    .px(px(t.space.s3))
                    .child(label)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        if let Some(panel) = this.android.panel.as_mut() {
                            let m = &mut panel.mirror;
                            let current = if m.height == 0 {
                                380
                            } else {
                                i32::from(m.height)
                            };
                            m.height = (current + delta).clamp(140, 940) as u16;
                        }
                        cx.notify();
                    })),
            );
        }
        view = view
            .child(controls)
            .child("Caracteres especiales: usa el teclado en pantalla de Android.");
        let Some(frame) = &m.frame else {
            return view.child("Esperando pantalla / arranque del emulador…");
        };
        let (render, geo, dims) = (frame.clone(), m.bounds.clone(), m.dimensions);
        let (visible, window_handle) = (m.visible.clone(), m.window.clone());
        let screen = canvas(
            move |bounds, _, _| {
                let scale = (f32::from(bounds.size.width) / dims.0 as f32)
                    .min(f32::from(bounds.size.height) / dims.1 as f32);
                let size = size(px(dims.0 as f32 * scale), px(dims.1 as f32 * scale));
                let rect = Bounds::new(
                    point(
                        bounds.origin.x + (bounds.size.width - size.width) / 2.,
                        bounds.origin.y,
                    ),
                    size,
                );
                geo.set(Some(rect));
                rect
            },
            move |bounds, rect, window, _| {
                window_handle.set(Some(window.window_handle()));
                let intersection = rect.intersect(&window.content_mask().bounds);
                let shown = intersection.size.width > Pixels::default()
                    && intersection.size.height > Pixels::default();
                visible.set(Some(shown));
                if !shown {
                    return;
                }
                let _ =
                    window.paint_image(bounds, rect, Corners::default(), render.clone(), 0, false);
            },
        )
        .size_full();
        view.child(
            div()
                .id("android-mirror-surface")
                .w_full()
                .h(px(if m.height == 0 {
                    380.
                } else {
                    f32::from(m.height)
                }))
                .min_h(px(t.space.s4 * 6.))
                .overflow_hidden()
                .child(screen)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, e: &MouseDownEvent, window, cx| {
                        if let Some(panel) = this.android.panel.as_mut() {
                            let m = &mut panel.mirror;
                            m.down = m
                                .bounds
                                .get()
                                .and_then(|b| coordinate(b, e.position, m.dimensions));
                            if m.down.is_some() {
                                m.keyboard = true;
                                window.focus(&this.focus, cx);
                                cx.stop_propagation();
                                cx.notify();
                            }
                        }
                    }),
                )
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, e: &MouseUpEvent, _, cx| {
                        if let Some(panel) = this.android.panel.as_mut() {
                            let m = &mut panel.mirror;
                            if let (Some(start), Some(end)) = (
                                m.down.take(),
                                m.bounds
                                    .get()
                                    .and_then(|b| coordinate(b, e.position, m.dimensions)),
                            ) {
                                m.push(if start.0.abs_diff(end.0) + start.1.abs_diff(end.1) < 12 {
                                    Input::Tap(end.0, end.1)
                                } else {
                                    Input::Swipe(start.0, start.1, end.0, end.1)
                                });
                                cx.stop_propagation();
                            }
                        }
                    }),
                )
                .on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(|this, _: &MouseUpEvent, _, _| {
                        if let Some(panel) = this.android.panel.as_mut() {
                            panel.mirror.down = None;
                        }
                    }),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{coordinate, decode, emulator, key_input, Mirror, QUEUE_LIMIT};
    use agm_mobile::screen::Input;
    use gpui::{point, px, size, Bounds, Keystroke};

    #[test]
    fn only_emulators_are_allowed() {
        assert!(emulator("emulator-5554"));
        for s in ["phone", "emulator-", "emulator-5554;id", "emulator-１２"] {
            assert!(!emulator(s));
        }
    }
    #[test]
    fn scales_coordinates_and_rejects_margins() {
        let rect = Bounds::new(point(px(20.), px(40.)), size(px(100.), px(200.)));
        assert_eq!(
            coordinate(rect, point(px(70.), px(140.)), (1080, 2160)),
            Some((540, 1080))
        );
        assert_eq!(
            coordinate(rect, point(px(19.), px(140.)), (1080, 2160)),
            None
        );
        assert_eq!(
            coordinate(rect, point(px(120.), px(140.)), (1080, 2160)),
            None
        );
        assert_eq!(coordinate(rect, point(px(70.), px(140.)), (0, 2160)), None);
    }
    #[test]
    fn input_is_bounded_and_cancelled_on_drop() {
        let mut m = Mirror::default();
        m.serial = Some("emulator-5554".into());
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        m.stop = Some(stop.clone());
        for _ in 0..100 {
            m.push(Input::Key(3));
        }
        assert_eq!(m.queue.len(), QUEUE_LIMIT);
        drop(m);
        assert!(stop.load(std::sync::atomic::Ordering::Acquire));
    }
    #[test]
    fn keyboard_maps_navigation_and_rejects_shortcuts() {
        assert!(matches!(
            key_input(&Keystroke::parse("left").unwrap()),
            Some(Input::Key(21))
        ));
        assert!(key_input(&Keystroke::parse("ctrl-c").unwrap()).is_none());
        assert!(decode(vec![0, 1, 2]).is_err());
    }
    #[test]
    fn png_is_bgra_and_keeps_device_dimensions() {
        use image::ImageEncoder;
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(&[1, 2, 3, 255], 1, 1, image::ExtendedColorType::Rgba8)
            .unwrap();
        let (frame, dimensions) = decode(png).unwrap();
        assert_eq!(dimensions, (1, 1));
        assert_eq!(frame.as_bytes(0).unwrap(), &[3, 2, 1, 255]);
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(&vec![0; 4097 * 4], 4097, 1, image::ExtendedColorType::Rgba8)
            .unwrap();
        assert!(decode(png).is_err());
    }
}
