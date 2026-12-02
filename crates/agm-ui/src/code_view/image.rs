//! Story 74 (FR-55/56, architecture §11.4, S158–S165): MODO IMAGEN del visor. No es una vista nueva: reutiliza la
//! cabecera (nombre, icono, git, «×»), el foco, la vigilancia de disco de la story 68 y la vista previa con clic simple
//! (cada apertura crea un `CodeView`; al soltarse el anterior, su carga en vuelo se descarta en `this.update`).
//!
//! - Lectura y decodificación en un hilo propio (`agm_core::imgload`: 64 KiB y luego completo; WSL por el helper,
//!   Windows con `std::fs`); el `RenderImage` se crea también fuera del hilo de la UI. Cada carga lleva una generación:
//!   la obsoleta (recarga más nueva, «Abrir como texto») se descarta.
//! - Nunca hay edición, cursor de texto ni guardado: `begin_edit`, `auto_edit` y `can_edit` excluyen este modo.
//! - Vista: «Ajustar» por defecto, 100 % (1 px de la imagen = 1 px de pantalla), zoom ×1,25 entre 10 % y 800 %
//!   (`agm_core::imgload::View`, puro y probado), Ctrl+rueda alrededor del puntero, arrastre, rueda/Mayús+rueda y barras
//!   de la story 69 en los dos ejes. Ajedrezado de 16 px con `image.checker_a/b`, solo bajo la parte visible.
//! - La textura se libera con `cx.drop_image` al sustituirla (recarga, «Abrir como texto») y al soltarse el visor.
//! - En reposo no hay temporizadores ni fotogramas pedidos: solo se repinta por eventos.
use super::*;
use agm_core::imgload::{self, ImgFail, View};
use agm_core::imgview::{self, ImgKind};

/// Píxeles de rueda por paso de zoom con Ctrl+rueda en un panel táctil (una muesca de rueda = un paso).
const WHEEL_PX_PER_STEP: f32 = 50.;

pub(super) enum ImgState {
    /// Aún sin pintar: la carga arranca en el primer `render` (necesita la escala del monitor para el SVG).
    Pending,
    Loading,
    Ready,
    Failed(ImgFail),
}

/// Imagen en pantalla.
pub(super) struct Shown {
    render: Arc<RenderImage>,
    kind: ImgKind,
    orig: (u32, u32),
    note: Option<String>,
}

/// Geometría compartida entre el lienzo (que mide la vista al pintar) y las barras.
#[derive(Default)]
pub(super) struct Geo {
    view: View,
    /// Tamaño al 100 % (px lógicos) y tamaño de la vista medido en el último pintado.
    base: (f32, f32),
    vp: (f32, f32),
}

impl Geo {
    fn ok(&self) -> bool {
        self.base.0 > 0. && self.base.1 > 0. && self.vp.0 > 0. && self.vp.1 > 0.
    }
}

/// Arrastre para mover: punto de agarre y desplazamiento de partida.
type Drag = Rc<Cell<Option<(Point<Pixels>, f32, f32)>>>;

pub(super) struct ImagePane {
    ext: ImgKind,
    pub(super) state: ImgState,
    shown: Option<Shown>,
    total: u64,
    gen: u64,
    /// Escala del monitor con la que se rasterizó el SVG.
    sf: f32,
    geo: Rc<RefCell<Geo>>,
    bar_v: crate::scrollbar::ScrollbarState,
    bar_h: crate::scrollbar::ScrollbarState,
    drag: Drag,
}

impl ImagePane {
    pub(super) fn new(ext: ImgKind, cx: &mut Context<CodeView>) -> Self {
        imgview::preload_fonts(); // el primer SVG con texto no paga la carga de fuentes del sistema
        ImagePane {
            ext,
            state: ImgState::Pending,
            shown: None,
            total: 0,
            gen: 0,
            sf: 1.,
            geo: Rc::new(RefCell::new(Geo::default())),
            bar_v: crate::scrollbar::ScrollbarState::new(cx),
            bar_h: crate::scrollbar::ScrollbarState::new(cx),
            drag: Rc::new(Cell::new(None)),
        }
    }
}

/// Fuente de las barras del visor de imágenes (los dos ejes): desplazamiento de la imagen escalada.
struct ImgScroll(Rc<RefCell<Geo>>);

impl crate::scrollbar::ScrollSource for ImgScroll {
    fn metrics(&self, axis: Axis) -> Option<agm_core::scrollbar::Metrics> {
        let g = self.0.borrow();
        if !g.ok() {
            return None;
        }
        let s = g.view.scale(g.base, g.vp);
        Some(match axis {
            Axis::Horizontal => agm_core::scrollbar::Metrics {
                content: g.base.0 * s,
                viewport: g.vp.0,
                offset: g.view.ox,
            },
            Axis::Vertical => agm_core::scrollbar::Metrics {
                content: g.base.1 * s,
                viewport: g.vp.1,
                offset: g.view.oy,
            },
        })
    }
    fn scroll_to(&self, axis: Axis, offset: f32) {
        let mut g = self.0.borrow_mut();
        let (base, vp) = (g.base, g.vp);
        match axis {
            Axis::Horizontal => g.view.ox = offset,
            Axis::Vertical => g.view.oy = offset,
        }
        g.view.clamp(base, vp);
    }
}

/// Órdenes de zoom (botones de la cabecera, teclas y Ctrl+rueda).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum ImgCmd {
    In,
    Out,
    Fit,
    Actual,
}

/// Lo que el hilo de carga devuelve.
/// Resultado de la carga y sello `(sha256, tamaño)` de lo leído (también si no es una imagen válida).
type Done = (
    Result<(Arc<RenderImage>, ImgKind, (u32, u32), Option<String>, u64), ImgFail>,
    Option<(String, u64)>,
);

/// QA 74: `drop_image(_, None)` solo alcanza las ventanas que NO están en préstamo; dentro de un manejador de la ventana
/// (clic en «Abrir como texto») la propia ventana está prestada y la textura se quedaría en su atlas. Se aplaza al vaciado
/// de efectos, cuando todas las ventanas han vuelto a su sitio.
fn drop_texture(render: Arc<RenderImage>, cx: &mut App) {
    cx.defer(move |cx| cx.drop_image(render, None));
}

impl CodeView {
    /// ¿El visor está en modo imagen?
    pub fn is_image(&self) -> bool {
        self.img.is_some()
    }

    /// Lanza (o relanza, en una recarga) la lectura y decodificación en un hilo propio.
    pub(super) fn image_load(&mut self, sf: f32, cx: &mut Context<Self>) {
        let Some(p) = self.img.as_mut() else { return };
        p.gen += 1;
        p.sf = sf;
        if matches!(p.state, ImgState::Pending) {
            p.state = ImgState::Loading; // en una recarga sigue lo que se veía (imagen o mensaje) hasta que llegue la nueva
        }
        let (gen, kind) = (p.gen, p.ext);
        let ep = self.epoch;
        let (root, pool, path) = (self.root.clone(), self.pool.clone(), self.path.clone());
        let t0 = Instant::now();
        let (tx, rx) = futures::channel::oneshot::channel::<Done>();
        let spawned = std::thread::Builder::new()
            .name("agm-imagen".into())
            .spawn(move || {
                let (r, stamp) = imgload::load(&root, &path, &pool, kind, sf);
                let r = r.map(|l| {
                    let (kind, orig, note) = (
                        l.decoded.kind,
                        (l.decoded.orig_w, l.decoded.orig_h),
                        l.decoded.shown_note(),
                    );
                    // la textura se prepara aquí: el hilo de la UI solo la instala
                    let render = Arc::new(RenderImage::new(vec![imgload::into_frame(l.decoded)]));
                    (render, kind, orig, note, l.total)
                });
                let _ = tx.send((r, stamp));
            });
        if let Err(e) = spawned {
            self.image_done(gen, (Err(ImgFail::Io(e.to_string())), None), t0, cx);
            return;
        }
        cx.spawn(async move |this, cx| {
            if let Ok(r) = rx.await {
                // visor ya soltado (vista previa sustituida, pestaña cerrada): la imagen se descarta sin llegar al atlas
                let _ = this.update(cx, |v, cx| {
                    if v.epoch == ep {
                        v.image_done(gen, r, t0, cx)
                    }
                });
            }
        })
        .detach();
        cx.notify();
    }

    fn image_done(&mut self, gen: u64, r: Done, t0: Instant, cx: &mut Context<Self>) {
        let Some(p) = self.img.as_mut() else { return };
        if gen != p.gen {
            return; // carga obsoleta (hubo otra más nueva)
        }
        let ms = t0.elapsed().as_secs_f64() * 1000.;
        let (r, stamp) = r;
        // Story 68: sello de lo leído (la recarga compara con él; mismo contenido ⇒ nada). Sin sello (demasiado grande,
        // error de E/S) no se vigila: cada comprobación releería hasta 50 MB.
        self.disk = stamp.map(|(sha, n)| DiskStamp::of_sha(&sha, n));
        self.disk_cap = imgload::READ_CAP;
        let old = match r {
            Ok((render, kind, orig, note, total)) => {
                (self.log)(format!(
                    "visor: imagen {} {}x{} ({} B{}) lista en {ms:.0} ms",
                    self.path,
                    orig.0,
                    orig.1,
                    total,
                    note.as_deref().map_or(String::new(), |n| format!(", {n}"))
                ));
                p.total = total;
                p.state = ImgState::Ready;
                p.shown.replace(Shown {
                    render,
                    kind,
                    orig,
                    note,
                })
            }
            Err(e) => {
                (self.log)(format!(
                    "visor: {} no se muestra como imagen: {e}",
                    self.path
                ));
                p.state = ImgState::Failed(e);
                p.shown.take()
            }
        };
        if let Some(old) = old {
            drop_texture(old.render, cx); // la textura anterior sale del atlas ya
        }
        self.status = Status::Ready;
        self.ext_resume(cx);
        cx.notify();
    }

    /// Recarga silenciosa (story 68 en modo imagen): sin cambios propios que proteger; conserva modo y escala.
    pub(super) fn image_reload(&mut self, cx: &mut Context<Self>) {
        let sf = self.img.as_ref().map_or(1., |p| p.sf);
        self.image_load(sf, cx);
    }

    /// Suelta la textura (al soltarse el visor o al pasar a texto).
    pub(super) fn image_release(&mut self, cx: &mut App) {
        if let Some(s) = self.img.as_mut().and_then(|p| p.shown.take()) {
            drop_texture(s.render, cx);
        }
    }

    /// «Abrir como texto»: sale del modo imagen y abre el archivo por el camino de texto de siempre (tope de 2 MiB).
    pub(super) fn force_text(&mut self, cx: &mut Context<Self>) {
        self.image_release(cx);
        self.img = None;
        (self.log)(format!("visor: {} se abre como texto", self.path));
        self.status = Status::Loading;
        self.disk = None;
        self.disk_cap = viewer::MAX_BYTES;
        self.reload_gen += 1; // las comprobaciones de disco en vuelo eran del modo imagen
        self.ext = ExtState::Clean;
        self.auto_edit = true; // ya es texto: se comporta como cualquier archivo de texto (story 55)
        self.restart_viewer(cx);
        cx.notify();
    }

    /// Zoom / ajustar / 100 %; `at` = punto de la vista que queda quieto (centro si `None`).
    pub(super) fn image_cmd(
        &mut self,
        cmd: ImgCmd,
        at: Option<(f32, f32)>,
        cx: &mut Context<Self>,
    ) {
        let Some(p) = self.img.as_ref() else { return };
        if p.shown.is_none() {
            return;
        }
        let mut g = p.geo.borrow_mut();
        let (base, vp) = (g.base, g.vp);
        match cmd {
            ImgCmd::In => g.view.zoom_in(at, base, vp),
            ImgCmd::Out => g.view.zoom_out(at, base, vp),
            ImgCmd::Fit => g.view.fit(),
            ImgCmd::Actual => g.view.actual(base, vp),
        }
        drop(g);
        cx.notify();
    }

    /// Teclas del modo imagen (`+ - 0 1` sin modificadores, Esc). `true` si se atendió.
    pub(super) fn image_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let m = &ev.keystroke.modifiers;
        if ev.keystroke.key == "escape" {
            cx.emit(CodeEvent::ReturnFocus);
            return true;
        }
        if m.control || m.alt || m.platform || m.function {
            return false;
        }
        let key = ev.keystroke.key.as_str();
        let ch = ev.keystroke.key_char.as_deref().unwrap_or("");
        let cmd = match (key, ch) {
            ("+", _) | (_, "+") | ("=", _) => ImgCmd::In,
            ("-", _) | (_, "-") => ImgCmd::Out,
            ("0", _) => ImgCmd::Fit,
            ("1", _) => ImgCmd::Actual,
            _ => return false,
        };
        self.image_cmd(cmd, None, cx);
        true
    }

    /// Resumen de la cabecera: «W×H · 1,2 MB · mostrada a W×H · 45 %».
    pub(super) fn image_info(&self) -> Option<String> {
        let p = self.img.as_ref()?;
        let s = p.shown.as_ref()?;
        let g = p.geo.borrow();
        let mut info = format!(
            "{}×{} · {}",
            s.orig.0,
            s.orig.1,
            imgview::human_bytes(p.total)
        );
        if let Some(n) = &s.note {
            info.push_str(" · ");
            info.push_str(n);
        }
        if g.ok() {
            info.push_str(&format!(" · {} %", g.view.percent(g.base, g.vp)));
        }
        Some(info)
    }

    /// Estado del modo imagen en una línea (gancho de pruebas y diagnóstico).
    #[cfg(feature = "test-hooks")]
    pub(super) fn image_state_line(&self) -> String {
        let Some(p) = self.img.as_ref() else {
            return format!(
                "modo=texto edicion={} estado={}",
                self.edit.is_some(),
                matches!(self.status, Status::Ready)
            );
        };
        let g = p.geo.borrow();
        let st = match &p.state {
            ImgState::Pending => "pendiente".to_string(),
            ImgState::Loading => "cargando".to_string(),
            ImgState::Ready => "lista".to_string(),
            ImgState::Failed(e) => format!("error({e})"),
        };
        format!(
            "modo=imagen estado={st} info={:?} zoom={:?} pct={} off=({:.1},{:.1}) max={:?} base={:?} vp={:?} edicion={} sello={}",
            self.image_info(),
            g.view.zoom,
            if g.ok() { g.view.percent(g.base, g.vp) } else { 0 },
            g.view.ox,
            g.view.oy,
            g.view.max_offset(g.base, g.vp),
            g.base,
            g.vp,
            self.edit.is_some(),
            self.disk.as_ref().map_or("-".to_string(), |d| d.sha256.chars().take(8).collect())
        )
    }

    /// ¿Hay imagen en pantalla (para los botones de zoom de la cabecera)?
    pub(super) fn image_shown(&self) -> bool {
        self.img.as_ref().is_some_and(|p| p.shown.is_some())
    }

    /// Botones `control` de la cabecera: Ajustar, 100 %, −, +.
    pub(super) fn image_buttons(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(t.space.s1))
            .flex_none()
            .child(
                th::control_button("img-ajustar", t)
                    .whitespace_nowrap()
                    .px(px(t.space.s2))
                    .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| {
                        this.image_cmd(ImgCmd::Fit, None, cx)
                    }))
                    .child("Ajustar"),
            )
            .child(
                th::control_button("img-100", t)
                    .whitespace_nowrap()
                    .px(px(t.space.s2))
                    .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| {
                        this.image_cmd(ImgCmd::Actual, None, cx)
                    }))
                    .child("100 %"),
            )
            .child(
                th::control_icon("img-menos", t)
                    .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| {
                        this.image_cmd(ImgCmd::Out, None, cx)
                    }))
                    .child("−"),
            )
            .child(
                th::control_icon("img-mas", t)
                    .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| {
                        this.image_cmd(ImgCmd::In, None, cx)
                    }))
                    .child("+"),
            )
    }

    /// Cuerpo del modo imagen.
    pub(super) fn render_image_body(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if matches!(self.img.as_ref().map(|p| &p.state), Some(ImgState::Pending)) {
            self.image_load(window.scale_factor(), cx);
        }
        let t = cx.theme();
        let c = th::color;
        let Some(p) = self.img.as_ref() else {
            return div().into_any_element();
        };
        if let ImgState::Failed(e) = &p.state {
            let too_large = e.too_large();
            return div()
                .p(px(t.space.s3))
                .flex()
                .flex_col()
                .gap(px(t.space.s3))
                .font_family(crate::fonts::ui_family())
                .child(div().text_color(c(t.status.error.fg)).child(e.to_string()))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(t.space.s2))
                        .child(
                            th::control_button("img-como-texto", t)
                                .whitespace_nowrap()
                                .px(px(t.space.s2))
                                .on_click(
                                    cx.listener(|this, _e: &ClickEvent, _w, cx| {
                                        this.force_text(cx)
                                    }),
                                )
                                .child("Abrir como texto"),
                        )
                        .when(too_large, |d| {
                            d.child(
                                th::control_button("img-en-arbol", t)
                                    .whitespace_nowrap()
                                    .px(px(t.space.s2))
                                    .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| {
                                        cx.emit(CodeEvent::Reveal(this.path.clone()))
                                    }))
                                    .child("Mostrar en el árbol"),
                            )
                        }),
                )
                .into_any_element();
        }
        let Some(s) = p.shown.as_ref() else {
            return div()
                .p(px(t.space.s3))
                .text_color(c(t.fg.muted))
                .font_family(crate::fonts::ui_family())
                .child("Cargando…")
                .into_any_element();
        };
        let sf = window.scale_factor();
        p.geo.borrow_mut().base = imgload::base_size(s.kind, s.orig, sf);
        let (geo, render, drag) = (p.geo.clone(), s.render.clone(), p.drag.clone());
        let (ca, cb, checker) = (c(t.image.checker_a), c(t.image.checker_b), t.image.checker);
        let painted = geo.borrow().vp;
        let lienzo = canvas(
            move |bounds, window, _cx| {
                let vp = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                let mut g = geo.borrow_mut();
                g.vp = vp;
                let (base, vp) = (g.base, g.vp);
                g.view.clamp(base, vp);
                if vp != painted {
                    // la cabecera (porcentaje de «Ajustar») se calculó con otro tamaño: un repintado más, solo en el cambio
                    window.request_animation_frame();
                }
                (
                    window.insert_hitbox(bounds, HitboxBehavior::Normal),
                    geo.clone(),
                )
            },
            move |bounds, (hitbox, geo), window, _cx| {
                let view_id = window.current_view();
                let (pl, overflow) = {
                    let g = geo.borrow();
                    let (mx, my) = g.view.max_offset(g.base, g.vp);
                    (g.view.place(g.base, g.vp), mx > 0. || my > 0.)
                };
                // origen en píxel de pantalla entero: el 100 % sale nítido
                let snap = |v: f32| (v * sf).round() / sf;
                let origin = point(
                    px(snap(f32::from(bounds.origin.x) + pl.left)),
                    px(snap(f32::from(bounds.origin.y) + pl.top)),
                );
                let img_b = Bounds::new(origin, size(px(pl.w), px(pl.h)));
                let vis = img_b.intersect(&bounds);
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    if vis.size.width > Pixels::ZERO && vis.size.height > Pixels::ZERO {
                        // Ajedrezado solo bajo la parte visible: fondo A y casillas B alineadas con la esquina de la imagen.
                        window.paint_quad(fill(vis, ca));
                        let (ox, oy) = (f32::from(origin.x), f32::from(origin.y));
                        let (vl, vt, vr, vb) = (
                            f32::from(vis.left()),
                            f32::from(vis.top()),
                            f32::from(vis.right()),
                            f32::from(vis.bottom()),
                        );
                        let (c0, c1) = (
                            ((vl - ox) / checker).floor() as i64,
                            ((vr - ox) / checker).ceil() as i64,
                        );
                        let (r0, r1) = (
                            ((vt - oy) / checker).floor() as i64,
                            ((vb - oy) / checker).ceil() as i64,
                        );
                        for r in r0..r1 {
                            for col in c0..c1 {
                                if (r + col).rem_euclid(2) == 1 {
                                    let cell = Bounds::new(
                                        point(
                                            px(ox + col as f32 * checker),
                                            px(oy + r as f32 * checker),
                                        ),
                                        size(px(checker), px(checker)),
                                    );
                                    let cell = cell.intersect(&vis);
                                    if cell.size.width > Pixels::ZERO
                                        && cell.size.height > Pixels::ZERO
                                    {
                                        window.paint_quad(fill(cell, cb));
                                    }
                                }
                            }
                        }
                        let _ = window.paint_image(
                            bounds,
                            img_b,
                            Corners::default(),
                            render.clone(),
                            0,
                            false,
                        );
                    }
                });
                // Cursor: mano si se puede arrastrar (nunca la «I» de texto).
                let dragging = drag.get().is_some();
                window.set_cursor_style(
                    if dragging {
                        CursorStyle::ClosedHand
                    } else if overflow {
                        CursorStyle::OpenHand
                    } else {
                        CursorStyle::Arrow
                    },
                    &hitbox,
                );

                // Pulsar sobre la imagen: empieza a moverla (el contenedor le da además el foco al visor).
                {
                    let (geo, drag, hitbox) = (geo.clone(), drag.clone(), hitbox.clone());
                    window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, cx| {
                        if phase != DispatchPhase::Bubble
                            || ev.button != MouseButton::Left
                            || !hitbox.is_hovered(window)
                        {
                            return;
                        }
                        let g = geo.borrow();
                        drag.set(Some((ev.position, g.view.ox, g.view.oy)));
                        cx.notify(view_id);
                    });
                }
                if let Some((p0, ox0, oy0)) = drag.get() {
                    // Arrastre en curso: todo el ratón de la ventana en Capture hasta soltar (sigue fuera de la vista).
                    let (geo2, drag2) = (geo.clone(), drag.clone());
                    window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _w, cx| {
                        if phase != DispatchPhase::Capture {
                            return;
                        }
                        if ev.pressed_button != Some(MouseButton::Left) {
                            drag2.set(None); // se perdió el soltar
                            cx.notify(view_id);
                            return;
                        }
                        let mut g = geo2.borrow_mut();
                        let (base, vp) = (g.base, g.vp);
                        let before = (g.view.ox, g.view.oy);
                        g.view.ox = ox0 - f32::from(ev.position.x - p0.x);
                        g.view.oy = oy0 - f32::from(ev.position.y - p0.y);
                        g.view.clamp(base, vp);
                        if (g.view.ox, g.view.oy) != before {
                            cx.notify(view_id);
                        }
                    });
                    let drag3 = drag.clone();
                    window.on_mouse_event(move |ev: &MouseUpEvent, phase, _w, cx| {
                        if phase == DispatchPhase::Capture && ev.button == MouseButton::Left {
                            drag3.set(None);
                            cx.notify(view_id);
                        }
                    });
                }
                // Rueda: desplaza (Mayús = a los lados); Ctrl+rueda = zoom alrededor del puntero.
                {
                    let geo = geo.clone();
                    window.on_mouse_event(move |ev: &ScrollEvent, phase, window, cx| {
                        if phase != DispatchPhase::Bubble || !hitbox.should_handle_scroll(window) {
                            return;
                        }
                        cx.stop_propagation();
                        let line = agm_theme::active().text.base.line;
                        let mut g = geo.borrow_mut();
                        let (base, vp) = (g.base, g.vp);
                        let before = g.view;
                        if ev.modifiers.control {
                            let steps = match ev.delta {
                                // una muesca = un paso ×1,25 (Windows entrega «líneas» ya multiplicadas por la preferencia del sistema)
                                ScrollDelta::Lines(l) => l.y.signum() * (l.y != 0.) as i32 as f32,
                                ScrollDelta::Pixels(p) => f32::from(p.y) / WHEEL_PX_PER_STEP,
                            };
                            let s = g.view.scale(base, vp);
                            // sin «acercar» al 10 % un «Ajustar» que ya está por debajo (ni alejar uno por encima del 800 %)
                            if (steps > 0. && s < imgload::ZOOM_MAX)
                                || (steps < 0. && s > imgload::ZOOM_MIN)
                            {
                                let at = (
                                    f32::from(ev.position.x - bounds.origin.x),
                                    f32::from(ev.position.y - bounds.origin.y),
                                );
                                g.view.set_scale_at(
                                    s * imgload::ZOOM_STEP.powf(steps),
                                    Some(at),
                                    base,
                                    vp,
                                );
                            }
                        } else {
                            let d = ev.delta.pixel_delta(px(line));
                            let (dx, dy) = if ev.modifiers.shift && f32::from(d.x) == 0. {
                                (f32::from(d.y), 0.)
                            } else {
                                (f32::from(d.x), f32::from(d.y))
                            };
                            g.view.pan(-dx, -dy, base, vp);
                        }
                        if g.view != before {
                            cx.notify(view_id);
                        }
                    });
                }
            },
        )
        .size_full();
        let p = self.img.as_ref().expect("modo imagen");
        div()
            .flex_1()
            .min_h_0()
            .relative()
            .overflow_hidden()
            .child(lienzo)
            .child(crate::scrollbar::scrollbar(
                &p.bar_v,
                ImgScroll(p.geo.clone()),
                Axis::Vertical,
            ))
            .child(crate::scrollbar::scrollbar(
                &p.bar_h,
                ImgScroll(p.geo.clone()),
                Axis::Horizontal,
            ))
            .into_any_element()
    }
}
