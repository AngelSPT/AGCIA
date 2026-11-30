//! Barra de título propia (story 38, FR-26, S54) y TODO lo específico de Win32 del marco de la ventana.
//!
//! Decisión (docs/architecture.md §8.5): `gpui-pre =0.3.12` ya trae lo necesario, sin tocar `vendor/gpui-pre-windows`:
//! `TitlebarOptions { appears_transparent: true }` activa `hide_title_bar` (cliente = toda la ventana, `WM_NCCALCSIZE`
//! con el borde superior calculado a mano, zona de redimensionado superior en `WM_NCHITTEST`, maximizado dentro del área
//! de trabajo) y `window_control_area(Drag|Min|Max|Close)` hace que `WM_NCHITTEST` devuelva `HTCAPTION`, `HTMINBUTTON`,
//! `HTMAXBUTTON` (menú de Snap Layouts) y `HTCLOSE`; el clic en los botones lo resuelve el propio backend en
//! `WM_NCLBUTTONUP` (minimizar/maximizar/`WM_CLOSE`), así que los botones NO manejan el ratón: solo se pintan.
//! `WM_CLOSE` sigue el camino de siempre (`on_window_should_close`, diálogo de S42) para el botón, Alt+F4 y «Cerrar»
//! del menú del sistema.
//!
//! **Reversa a la barra nativa oscura (R13): un único punto.** [`DEFAULT_MODE`] (o, sin recompilar, la variable de
//! entorno `AGM_TITLEBAR=native`) decide el modo; [`titlebar_options`] y [`custom`] son lo único que lo consulta.
use crate::theme as th;
use agm_theme::Theme;
use gpui::prelude::*;
use gpui::*;
use std::cell::RefCell;
use std::sync::OnceLock;
use th::ActiveTheme;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameMode {
    /// Sin decoraciones nativas y barra propia (FR-26).
    Custom,
    /// Barra de título nativa de Windows en modo oscuro (S43; reversa de R13).
    Native,
}

/// Modo por defecto. Cambiar a `Native` (o `AGM_TITLEBAR=native`) devuelve la barra nativa oscura.
pub const DEFAULT_MODE: FrameMode = FrameMode::Custom;

pub fn mode() -> FrameMode {
    static MODE: OnceLock<FrameMode> = OnceLock::new();
    *MODE.get_or_init(|| {
        if cfg!(not(windows)) {
            return FrameMode::Native;
        }
        match std::env::var("AGM_TITLEBAR").ok().as_deref() {
            Some("native") => FrameMode::Native,
            Some("custom") => FrameMode::Custom,
            _ => DEFAULT_MODE,
        }
    })
}

/// ¿Se dibuja la barra propia?
pub fn custom() -> bool {
    mode() == FrameMode::Custom
}

/// Opciones de barra de título para `open_window`: con la barra propia, `appears_transparent` (sin marco nativo).
pub fn titlebar_options(title: String) -> TitlebarOptions {
    TitlebarOptions {
        title: Some(title.into()),
        appears_transparent: custom(),
        ..Default::default()
    }
}

/// Título del sistema (barra de tareas, Alt+Tab): «AGCIA — {proyecto}», o «AGCIA» sin proyecto activo (Panel).
pub fn window_title(project: Option<&str>) -> String {
    match project {
        Some(p) if !p.is_empty() => format!("AGCIA — {p}"),
        _ => "AGCIA".to_string(),
    }
}

thread_local! {
    static LAST_TITLE: RefCell<String> = const { RefCell::new(String::new()) };
    static LAST_MAXIMIZED: RefCell<Option<bool>> = const { RefCell::new(None) };
}

/// Pone el título del sistema si cambió (barato: una comparación por fotograma). Vale en ambos modos.
pub(crate) fn sync_title(window: &mut Window, project: Option<&str>) {
    let title = window_title(project);
    LAST_TITLE.with(|l| {
        if *l.borrow() != title {
            window.set_window_title(&title);
            *l.borrow_mut() = title;
        }
    });
}

/// `true` si el estado maximizado cambió desde la última llamada (el glifo alterna maximizar/restaurar).
pub(crate) fn maximized_changed(window: &Window) -> bool {
    let now = window.is_maximized();
    LAST_MAXIMIZED.with(|l| l.replace(Some(now)) != Some(now))
}

// ---------------------------------------------------------------------------------------------------------------
// Pintado
// ---------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum Button {
    Minimize,
    Maximize,
    Close,
}

impl Button {
    fn id(self) -> &'static str {
        match self {
            Button::Minimize => "titlebar-min",
            Button::Maximize => "titlebar-max",
            Button::Close => "titlebar-close",
        }
    }
    fn area(self) -> WindowControlArea {
        match self {
            Button::Minimize => WindowControlArea::Min,
            Button::Maximize => WindowControlArea::Max,
            Button::Close => WindowControlArea::Close,
        }
    }
}

/// Transparente derivado del tema (`bg.base` sin opacidad): sin colores con nombre ni literales.
fn clear(t: &Theme) -> Hsla {
    th::color(t.bg.base).opacity(0.)
}

/// Glifo de trazo (`borders.glyph`) dentro de una caja de `widths.window_glyph`, con el color de texto heredado del
/// botón (así hover/pulsado cambian el color sin repetir lógica). Sin fuentes de iconos del sistema.
fn glyph(button: Button, maximized: bool, t: &'static Theme) -> AnyElement {
    // Cerrar es la «×» de la fuente de la interfaz, NO un trazo (`paint_path`): el primer trazo de la ventana hace que el
    // renderizador toque sus texturas MSAA de rutas (del tamaño de la ventana) y el Private WS sube ~21 MB (NFR-10, story 37).
    // Con quads y texto la ventana nunca usa esa tubería.
    if button == Button::Close {
        return th::text(div(), t.text.xl)
            .font_weight(th::weight(t.text.base.weight))
            .size(px(t.widths.window_glyph))
            .flex()
            .items_center()
            .justify_center()
            .child("×")
            .into_any_element();
    }
    canvas(
        |_, _, _| (),
        move |b, (), window, _| {
            let color = window.text_style().color;
            let side = px(t.widths.window_glyph);
            let stroke = px(t.borders.glyph);
            let sf = window.scale_factor();
            // Origen en píxeles físicos enteros: los trazos rectos quedan nítidos en cualquier escala.
            let snap = |v: Pixels| px((f32::from(v) * sf).round() / sf);
            let o = point(
                snap(b.origin.x + (b.size.width - side) / 2.),
                snap(b.origin.y + (b.size.height - side) / 2.),
            );
            let rect = |x: Pixels, y: Pixels, w: Pixels, h: Pixels| Bounds {
                origin: point(o.x + x, o.y + y),
                size: size(w, h),
            };
            match button {
                Button::Minimize => window.paint_quad(fill(
                    rect(Pixels::ZERO, (side - stroke) / 2., side, stroke),
                    color,
                )),
                Button::Maximize if !maximized => window.paint_quad(quad(
                    rect(Pixels::ZERO, Pixels::ZERO, side, side),
                    Pixels::ZERO,
                    clear(t),
                    stroke,
                    color,
                    BorderStyle::Solid,
                )),
                Button::Maximize => {
                    // Restaurar: cuadrado delantero y el borde superior/derecho del trasero (sin relleno: vale en cualquier fondo).
                    let (front, off) = (side * 0.8, side * 0.2);
                    window.paint_quad(quad(
                        rect(Pixels::ZERO, off, front, front),
                        Pixels::ZERO,
                        clear(t),
                        stroke,
                        color,
                        BorderStyle::Solid,
                    ));
                    window.paint_quad(fill(rect(off, Pixels::ZERO, front, stroke), color));
                    window.paint_quad(fill(
                        rect(side - stroke, Pixels::ZERO, stroke, front),
                        color,
                    ));
                }
                Button::Close => {}
            }
        },
    )
    .size(px(t.widths.window_glyph))
    .into_any_element()
}

/// Un botón de 46×32 (`widths.window_button` × `heights.title_bar`). Estados: reposo `fg.muted`; minimizar/maximizar
/// hover `bg.raised`/`fg.primary` y pulsado `bg.surface`; cerrar hover `status.error.tint`/`status.error.fg` y pulsado
/// el mismo fondo con borde interior de 1 px `status.error.fg` (sin rojo de sistema).
fn button(b: Button, maximized: bool, label: &'static str, t: &'static Theme) -> Stateful<Div> {
    let c = th::color;
    let (hover_bg, hover_fg, press_bg, press_fg, ring) = match b {
        Button::Close => (
            t.status.error.tint,
            t.status.error.fg,
            t.status.error.tint,
            t.status.error.fg,
            Some(t.status.error.fg),
        ),
        _ => (t.bg.raised, t.fg.primary, t.bg.surface, t.fg.primary, None),
    };
    div()
        .id(b.id())
        .window_control_area(b.area())
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .w(px(t.widths.window_button))
        .h_full()
        .border(px(t.borders.hairline))
        .border_color(clear(t))
        .text_color(c(t.fg.muted))
        .hover(move |s| s.bg(c(hover_bg)).text_color(c(hover_fg)))
        .active(move |s| {
            let s = s.bg(c(press_bg)).text_color(c(press_fg));
            match ring {
                Some(r) => s.border_color(c(r)),
                None => s,
            }
        })
        .role(Role::Button)
        .aria_label(label)
        // El ratón lo resuelve el backend (`WM_NCLBUTTONUP`). Este clic solo llega por accesibilidad/teclado (UIA «Invocar»).
        .on_click(move |e, _w, _cx| {
            if matches!(e, ClickEvent::Keyboard(_)) {
                post_syscommand(match (b, maximized) {
                    (Button::Minimize, _) => Sys::Minimize,
                    (Button::Maximize, false) => Sys::Maximize,
                    (Button::Maximize, true) => Sys::Restore,
                    (Button::Close, _) => Sys::Close,
                });
            }
        })
        .child(glyph(b, maximized, t))
}

/// Botón de menú de la barra («Archivo», «Ayuda»; story 44 y 67): el estado y el desplegable los pone `WorkspaceView`; aquí
/// solo se pinta y se ancla. Va ENTRE la marca y la zona `Drag`, fuera de ella (un hijo de una zona `HTCAPTION` no recibe ratón).
pub(crate) type Toggle = Box<dyn Fn(&mut Window, &mut App)>;

pub(crate) struct BarMenu {
    /// Identificador del elemento (`titlebar-archivo`, `titlebar-ayuda`) y rótulo visible.
    pub id: &'static str,
    pub label: &'static str,
    pub open: bool,
    /// Clic de ratón (se resuelve en `mouse_down`, como la marca, porque abrir/cerrar no espera al `mouse_up`).
    pub on_toggle: Toggle,
    /// Desplegable, anclado debajo del botón.
    pub menu: Option<AnyElement>,
}

/// La barra de 32 px: marca «<A>», botón «Archivo», nombre del proyecto (zona arrastrable) y tres botones. `project` = `None` en «Panel».
pub(crate) fn titlebar(
    project: Option<&str>,
    file: BarMenu,
    help: BarMenu,
    window: &Window,
    cx: &App,
) -> impl IntoElement {
    let t = cx.theme();
    let c = th::color;
    let active = window.is_window_active();
    let maximized = window.is_maximized();
    let name = project
        .filter(|p| !p.is_empty())
        .unwrap_or("AGCIA")
        .to_string();
    // Ventana inactiva: marca y nombre atenuados a `fg.muted` (los glifos ya están en reposo en `fg.muted`).
    let (bracket, letter, text) = if active {
        (t.fg.muted, t.accent.base, t.fg.secondary)
    } else {
        (t.fg.muted, t.fg.muted, t.fg.muted)
    };
    let logo = th::text(div(), t.text.md)
        .id("titlebar-logo")
        .flex_none()
        .flex()
        .flex_row()
        .items_center()
        .h_full()
        .pl(px(t.space.s3))
        .pr(px(t.space.s2))
        .font_family(crate::fonts::terminal_family())
        .font_weight(th::weight(t.text.xl.weight))
        .role(Role::Button)
        .aria_label("Menú de la ventana")
        .on_mouse_down(MouseButton::Left, |_e, _w, cx| {
            // El menú del sistema es modal: se abre DESPUÉS de este manejador (mensaje en cola), no dentro de él.
            post_syscommand(Sys::KeyMenu);
            cx.stop_propagation();
        })
        .child(div().text_color(c(bracket)).child("<"))
        .child(div().text_color(c(letter)).child("A"))
        .child(div().text_color(c(bracket)).child(">"));
    let menu_button = |m: BarMenu| {
        let BarMenu {
            id,
            label,
            open,
            on_toggle,
            menu,
        } = m;
        let (fg, bg) = if open {
            (t.fg.primary, t.bg.surface)
        } else if active {
            (t.fg.secondary, t.bg.base)
        } else {
            (t.fg.muted, t.bg.base)
        };
        div()
            .id(SharedString::from(format!("{id}-anchor")))
            .relative()
            .flex_none()
            .h_full()
            .child(
                th::text(div(), t.text.base)
                    .id(id)
                    .flex()
                    .items_center()
                    .h_full()
                    .px(px(t.space.s3))
                    .bg(c(bg))
                    .text_color(c(fg))
                    .hover(move |s| s.bg(c(t.bg.raised)).text_color(c(t.fg.primary)))
                    .active(move |s| s.bg(c(t.bg.surface)).text_color(c(t.fg.primary)))
                    .role(Role::Button)
                    .aria_label(label)
                    .on_mouse_down(MouseButton::Left, move |_e, w, cx| {
                        on_toggle(w, cx);
                        cx.stop_propagation();
                    })
                    .child(label),
            )
            .when_some(menu, |d, m| d.child(deferred(m).with_priority(1)))
    };
    let archivo = menu_button(file);
    let ayuda = menu_button(help);
    let drag = th::text(div(), t.text.base)
        .id("titlebar-drag")
        .window_control_area(WindowControlArea::Drag)
        .flex_1()
        .min_w_0()
        .h_full()
        .flex()
        .items_center()
        .px(px(t.space.s2))
        .text_color(c(text))
        .child(
            div()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(name),
        );
    div()
        .id("titlebar")
        .flex_none()
        .flex()
        .flex_row()
        .items_center()
        .w_full()
        .h(px(t.heights.title_bar))
        .bg(c(t.bg.base))
        .border_b(px(t.borders.hairline))
        .border_color(c(t.border.subtle))
        .font_family(crate::fonts::ui_family())
        .child(logo)
        .child(archivo)
        .child(ayuda)
        .child(drag)
        .child(
            div()
                .flex_none()
                .flex()
                .flex_row()
                .h_full()
                .child(button(Button::Minimize, maximized, "Minimizar", t))
                .child(button(
                    Button::Maximize,
                    maximized,
                    if maximized { "Restaurar" } else { "Maximizar" },
                    t,
                ))
                .child(button(Button::Close, maximized, "Cerrar", t)),
        )
}

// ---------------------------------------------------------------------------------------------------------------
// Win32 (único módulo con llamadas al sistema para el marco)
// ---------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy)]
enum Sys {
    Minimize,
    Maximize,
    Restore,
    Close,
    /// Equivale a Alt+Espacio: abre el menú del sistema (con el estado de cada entrada que calcula Windows).
    KeyMenu,
}

/// Alt+Espacio (sin Ctrl ni Mays): atajo del menú del sistema.
pub(crate) fn is_system_menu_chord(ks: &Keystroke) -> bool {
    let m = &ks.modifiers;
    ks.key == "space" && m.alt && !m.control && !m.shift && !m.platform
}

/// Abre el menú del sistema de la ventana (como Alt+Espacio sobre la barra nativa).
pub(crate) fn open_system_menu() {
    post_syscommand(Sys::KeyMenu);
}

/// Ventana principal del hilo de UI (la única visible).
#[cfg(windows)]
fn main_hwnd(visible_only: bool) -> Option<windows::Win32::Foundation::HWND> {
    use windows::core::BOOL;
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::WindowsAndMessaging::{EnumThreadWindows, IsWindowVisible};
    unsafe extern "system" fn cb(hwnd: HWND, data: LPARAM) -> BOOL {
        let (found, visible_only) = unsafe { &mut *(data.0 as *mut (HWND, bool)) };
        if !*visible_only || unsafe { IsWindowVisible(hwnd) }.as_bool() {
            *found = hwnd;
            return BOOL(0);
        }
        BOOL(1)
    }
    let mut st = (HWND::default(), visible_only);
    unsafe {
        let _ = EnumThreadWindows(
            GetCurrentThreadId(),
            Some(cb),
            LPARAM(&mut st as *mut _ as isize),
        );
    }
    (!st.0 .0.is_null()).then_some(st.0)
}

/// Story 98: `HWND` de la ventana principal como `isize` (0 si no hay o no es Windows), propietario de los diálogos nativos.
/// Llamar desde el hilo de UI.
pub(crate) fn main_hwnd_raw() -> isize {
    #[cfg(windows)]
    {
        main_hwnd(true).map_or(0, |h| h.0 as isize)
    }
    #[cfg(not(windows))]
    {
        0
    }
}

/// `WM_SYSCOMMAND` en cola hacia la ventana: pasa por `DefWindowProc` igual que la barra nativa (`SC_CLOSE` -> `WM_CLOSE`
/// -> diálogo de S42 con `claude` en primer plano).
fn post_syscommand(cmd: Sys) {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{
            PostMessageW, SC_CLOSE, SC_KEYMENU, SC_MAXIMIZE, SC_MINIMIZE, SC_RESTORE, WM_SYSCOMMAND,
        };
        let Some(h) = main_hwnd(true) else { return };
        let (sc, lp) = match cmd {
            Sys::Minimize => (SC_MINIMIZE, 0),
            Sys::Maximize => (SC_MAXIMIZE, 0),
            Sys::Restore => (SC_RESTORE, 0),
            Sys::Close => (SC_CLOSE, 0),
            Sys::KeyMenu => (SC_KEYMENU, isize::from(b' ')),
        };
        unsafe {
            let _ = PostMessageW(Some(h), WM_SYSCOMMAND, WPARAM(sc as usize), LPARAM(lp));
        }
    }
    #[cfg(not(windows))]
    let _ = cmd;
}

/// Tras crear la ventana: esquinas redondeadas de Windows 11 y borde de 1 px con `border.default` (sin ellos, con el
/// marco nativo quitado, parecería un rectángulo plano). La sombra la da DWM al conservar `WS_THICKFRAME`. No hace nada
/// en modo nativo ni en Windows 10 (los atributos se ignoran).
pub(crate) fn configure_window() {
    #[cfg(windows)]
    {
        use windows::Win32::Graphics::Dwm::{
            DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
        };
        if !custom() {
            return;
        }
        let Some(h) = main_hwnd(false) else { return };
        let rgb = agm_theme::active().border.default;
        // COLORREF = 0x00BBGGRR.
        let colorref: u32 = ((rgb & u32::from(u8::MAX)) << 16)
            | (rgb & (u32::from(u8::MAX) << 8))
            | ((rgb >> 16) & u32::from(u8::MAX));
        let round = DWMWCP_ROUND;
        unsafe {
            let _ = DwmSetWindowAttribute(
                h,
                DWMWA_BORDER_COLOR,
                &colorref as *const _ as _,
                std::mem::size_of::<u32>() as u32,
            );
            let _ = DwmSetWindowAttribute(
                h,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &round as *const _ as _,
                std::mem::size_of_val(&round) as u32,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{window_title, FrameMode, DEFAULT_MODE};

    #[test]
    fn titulo_del_sistema_sigue_al_proyecto() {
        assert_eq!(window_title(Some("agcia")), "AGCIA — agcia");
        assert_eq!(window_title(None), "AGCIA");
        assert_eq!(window_title(Some("")), "AGCIA");
    }

    #[test]
    fn por_defecto_la_barra_es_propia() {
        assert_eq!(DEFAULT_MODE, FrameMode::Custom);
    }
}
