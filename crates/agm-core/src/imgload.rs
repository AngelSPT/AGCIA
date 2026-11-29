//! Story 74 (FR-55/56, architecture §11.4): lectura en dos fases del visor de imágenes y aritmética de la vista
//! (ajustar, 100 %, zoom ×1,25 entre 10 % y 800 %, zoom alrededor de un punto, desplazamiento acotado). Puro y sin GPUI:
//! la UI (`agm-ui::code_view::image`) solo pinta y cablea eventos.
//!
//! Lectura (hilo de fondo): (1) `HEAD_BYTES` para firma, tamaño total y dimensiones de cabecera; si supera los límites
//! (50 MB / 100 MP; SVG 10 MB) se para sin leer más. (2) Lectura completa con tope `MAX_FILE_BYTES` y decodificación con
//! [`crate::imgview`]. WSL lee con el helper (`READ_FILE`) y Windows con `std::fs` (`viewer::read_bytes`): mismo resultado.
use crate::imgview::{self, Decoded, ImgError, ImgKind};
use crate::tree::{HelperPool, Root};
use std::fmt;

/// Imagen leída y decodificada, con el hash de los bytes leídos (sello de disco de la story 68).
#[derive(Debug)]
pub struct ImgLoaded {
    pub decoded: Decoded,
    /// Tamaño del archivo en bytes.
    pub total: u64,
    /// SHA-256 (hex) de los bytes completos (leídos con tope [`READ_CAP`], el mismo que usa la recarga).
    pub sha256: String,
}

/// Tope de lectura de la fase 2 (y de las comprobaciones de recarga en modo imagen).
pub const READ_CAP: u64 = imgview::MAX_FILE_BYTES;

/// Por qué no se muestra la imagen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImgFail {
    /// Error de imagen (formato, truncado, límites…). `Display` ya empieza por «No se puede mostrar esta imagen: ».
    Img(ImgError),
    /// No se pudo leer el archivo.
    Io(String),
    /// El helper de WSL devolvió menos bytes de los que tiene el archivo (helper anterior a la story 74, tope de 16 MiB).
    ShortRead { got: u64, total: u64 },
}

impl ImgFail {
    /// Supera los límites de tamaño (el mensaje ofrece además «Mostrar en el árbol»).
    pub fn too_large(&self) -> bool {
        matches!(
            self,
            ImgFail::Img(ImgError::TooLarge(_)) | ImgFail::ShortRead { .. }
        )
    }
}

impl fmt::Display for ImgFail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ImgFail::Img(e) => write!(f, "{e}"),
            ImgFail::Io(e) => write!(f, "No se puede mostrar esta imagen: {e}"),
            ImgFail::ShortRead { got, total } => write!(
                f,
                "No se puede mostrar esta imagen: solo se pudieron leer {} de {} (el helper de WSL instalado es antiguo: reinstálalo con scripts/install-helper.sh)",
                imgview::human_bytes(*got),
                imgview::human_bytes(*total)
            ),
        }
    }
}

/// Lee y decodifica `path` en dos fases. `scale` = escala del monitor (rasterizado del SVG). Bloqueante: hilo de fondo.
pub fn load(
    root: &Root,
    path: &str,
    pool: &HelperPool,
    ext_kind: ImgKind,
    scale: f32,
) -> (Result<ImgLoaded, ImgFail>, Option<(String, u64)>) {
    load_stamped(
        &|max| crate::viewer::read_bytes(root, path, pool, max),
        ext_kind,
        scale,
    )
}

/// [`load`] con el lector inyectado (`max` ⇒ `(datos, truncado, total)`), para probarlo sin disco ni helper.
pub fn load_with(
    read: &dyn Fn(u64) -> Result<(Vec<u8>, bool, u64), String>,
    ext_kind: ImgKind,
    scale: f32,
) -> Result<ImgLoaded, ImgFail> {
    load_stamped(read, ext_kind, scale).0
}

/// Como [`load_with`], y además el sello `(sha256, tamaño)` del archivo completo cuando se llegó a leer entero, también
/// si no es una imagen válida (la recarga de la story 68 lo compara: sin él, cada comprobación lo releería). `None` si
/// no se leyó entero (demasiado grande, error de E/S).
pub fn load_stamped(
    read: &dyn Fn(u64) -> Result<(Vec<u8>, bool, u64), String>,
    ext_kind: ImgKind,
    scale: f32,
) -> (Result<ImgLoaded, ImgFail>, Option<(String, u64)>) {
    // Fase 1: firma, tamaño y dimensiones de cabecera.
    let (head, truncated, total) = match read(imgview::HEAD_BYTES as u64) {
        Ok(r) => r,
        Err(e) => return (Err(ImgFail::Io(e)), None),
    };
    let whole = !truncated && head.len() as u64 == total;
    let stamp_of = |b: &[u8]| Some((crate::filewatch::sha_hex(b), b.len() as u64));
    let hdr = match imgview::header(ext_kind, &head, total) {
        Ok(h) => h,
        Err(e) => {
            return (
                Err(ImgFail::Img(e)),
                if whole { stamp_of(&head) } else { None },
            )
        }
    };
    // Fase 2: el archivo completo (si la cabecera no lo era ya).
    let bytes = if whole {
        head
    } else {
        drop(head);
        let (data, _, total2) = match read(READ_CAP) {
            Ok(r) => r,
            Err(e) => return (Err(ImgFail::Io(e)), None),
        };
        if (data.len() as u64) < total2.min(READ_CAP) {
            return (
                Err(ImgFail::ShortRead {
                    got: data.len() as u64,
                    total: total2,
                }),
                None,
            );
        }
        // El archivo creció más allá del tope entre las dos lecturas.
        if let Err(e) = imgview::check_limits(total2, 0, 0) {
            return (Err(ImgFail::Img(e)), None);
        }
        data
    };
    let total = bytes.len() as u64;
    let sha256 = crate::filewatch::sha_hex(&bytes);
    let stamp = Some((sha256.clone(), total));
    let decoded = if hdr.kind == ImgKind::Svg {
        imgview::decode_svg(&bytes, scale)
    } else {
        imgview::decode(hdr.kind, &bytes)
    };
    drop(bytes);
    (
        decoded
            .map(|decoded| ImgLoaded {
                decoded,
                total,
                sha256,
            })
            .map_err(ImgFail::Img),
        stamp,
    )
}

/// Fotograma para `gpui::RenderImage::new` (BGRA con alfa recto, como lo espera gpui). Consume los píxeles: no queda
/// una segunda copia en CPU.
pub fn into_frame(d: Decoded) -> image::Frame {
    image::Frame::new(d.bgra)
}

// ------------------------------------------------------------------------------------------- vista

/// Escala mínima y máxima del zoom (10 % – 800 %) y paso de `+`/`−`/Ctrl+rueda.
pub const ZOOM_MIN: f32 = 0.10;
pub const ZOOM_MAX: f32 = 8.0;
pub const ZOOM_STEP: f32 = 1.25;

/// Modo de escala: «Ajustar» sigue al tamaño de la vista; `Scale` es fija (1.0 = 100 %).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Zoom {
    Fit,
    Scale(f32),
}

/// Geometría resuelta de un fotograma, en píxeles lógicos relativos a la esquina de la vista.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    /// Escala efectiva (1.0 = 100 %).
    pub scale: f32,
    /// Tamaño de la imagen pintada.
    pub w: f32,
    pub h: f32,
    /// Esquina superior izquierda de la imagen (centrada en el eje en que cabe).
    pub left: f32,
    pub top: f32,
}

/// Estado de la vista: modo de escala y desplazamiento (px lógicos dentro de la imagen escalada).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub zoom: Zoom,
    pub ox: f32,
    pub oy: f32,
}

impl Default for View {
    fn default() -> Self {
        View {
            zoom: Zoom::Fit,
            ox: 0.0,
            oy: 0.0,
        }
    }
}

/// `base` = tamaño de la imagen al 100 % en px lógicos; `vp` = tamaño de la vista.
impl View {
    /// Escala «Ajustar»: la mayor que cabe entera, sin ampliar por encima del 100 %.
    pub fn fit_scale(base: (f32, f32), vp: (f32, f32)) -> f32 {
        if base.0 <= 0.0 || base.1 <= 0.0 || vp.0 <= 0.0 || vp.1 <= 0.0 {
            return 1.0;
        }
        (vp.0 / base.0).min(vp.1 / base.1).clamp(0.001, 1.0)
    }

    pub fn scale(&self, base: (f32, f32), vp: (f32, f32)) -> f32 {
        match self.zoom {
            Zoom::Fit => Self::fit_scale(base, vp),
            Zoom::Scale(s) => s,
        }
    }

    /// Porcentaje mostrado en la cabecera.
    pub fn percent(&self, base: (f32, f32), vp: (f32, f32)) -> u32 {
        (self.scale(base, vp) * 100.0).round() as u32
    }

    /// Desplazamiento máximo por eje (0 si la imagen cabe).
    pub fn max_offset(&self, base: (f32, f32), vp: (f32, f32)) -> (f32, f32) {
        let s = self.scale(base, vp);
        ((base.0 * s - vp.0).max(0.0), (base.1 * s - vp.1).max(0.0))
    }

    /// Acota el desplazamiento a la imagen escalada (tras zoom, recarga o cambio de tamaño de la vista).
    pub fn clamp(&mut self, base: (f32, f32), vp: (f32, f32)) {
        let (mx, my) = self.max_offset(base, vp);
        self.ox = self.ox.clamp(0.0, mx);
        self.oy = self.oy.clamp(0.0, my);
    }

    /// Geometría del fotograma (con el desplazamiento ya acotado).
    pub fn place(&self, base: (f32, f32), vp: (f32, f32)) -> Placed {
        let s = self.scale(base, vp);
        let (w, h) = (base.0 * s, base.1 * s);
        let (mx, my) = self.max_offset(base, vp);
        let left = if w <= vp.0 {
            (vp.0 - w) / 2.0
        } else {
            -self.ox.clamp(0.0, mx)
        };
        let top = if h <= vp.1 {
            (vp.1 - h) / 2.0
        } else {
            -self.oy.clamp(0.0, my)
        };
        Placed {
            scale: s,
            w,
            h,
            left,
            top,
        }
    }

    /// Fija la escala `s` (acotada a 10–800 %) manteniendo quieto el punto `at` de la vista (centro si `None`).
    pub fn set_scale_at(
        &mut self,
        s: f32,
        at: Option<(f32, f32)>,
        base: (f32, f32),
        vp: (f32, f32),
    ) {
        let s = s.clamp(ZOOM_MIN, ZOOM_MAX);
        let before = self.place(base, vp);
        let at = at.unwrap_or((vp.0 / 2.0, vp.1 / 2.0));
        // Fracción de la imagen bajo el punto (acotada: fuera de la imagen se ancla en su borde).
        let fx = if before.w > 0.0 {
            ((at.0 - before.left) / before.w).clamp(0.0, 1.0)
        } else {
            0.5
        };
        let fy = if before.h > 0.0 {
            ((at.1 - before.top) / before.h).clamp(0.0, 1.0)
        } else {
            0.5
        };
        self.zoom = Zoom::Scale(s);
        self.ox = fx * base.0 * s - at.0;
        self.oy = fy * base.1 * s - at.1;
        self.clamp(base, vp);
    }

    /// `+` / Ctrl+rueda arriba: ×1,25 (hasta 800 %).
    pub fn zoom_in(&mut self, at: Option<(f32, f32)>, base: (f32, f32), vp: (f32, f32)) {
        let s = self.scale(base, vp);
        if s < ZOOM_MAX {
            self.set_scale_at((s * ZOOM_STEP).min(ZOOM_MAX), at, base, vp);
        }
    }

    /// `−` / Ctrl+rueda abajo: ÷1,25 (hasta 10 %; si «Ajustar» ya está por debajo, no hace nada).
    pub fn zoom_out(&mut self, at: Option<(f32, f32)>, base: (f32, f32), vp: (f32, f32)) {
        let s = self.scale(base, vp);
        if s > ZOOM_MIN {
            self.set_scale_at((s / ZOOM_STEP).max(ZOOM_MIN), at, base, vp);
        }
    }

    /// `0`: «Ajustar».
    pub fn fit(&mut self) {
        *self = View::default();
    }

    /// `1`: 100 %, centrado en el centro de la vista.
    pub fn actual(&mut self, base: (f32, f32), vp: (f32, f32)) {
        self.set_scale_at(1.0, None, base, vp);
    }

    /// Arrastre/rueda: mueve el desplazamiento `(dx, dy)` px (positivo = hacia abajo/derecha de la imagen).
    pub fn pan(&mut self, dx: f32, dy: f32, base: (f32, f32), vp: (f32, f32)) {
        self.ox += dx;
        self.oy += dy;
        self.clamp(base, vp);
    }
}

/// Tamaño al 100 % en px lógicos. Ráster: 1 píxel ORIGINAL = 1 píxel de pantalla (nítido con DPI 125/150 %) aunque la
/// textura se redujera por sus topes. SVG: tamaño intrínseco en px CSS (se rasterizó a `escala` del monitor).
pub fn base_size(kind: ImgKind, orig: (u32, u32), screen_scale: f32) -> (f32, f32) {
    let sf = if screen_scale > 0.0 {
        screen_scale
    } else {
        1.0
    };
    match kind {
        ImgKind::Svg => (orig.0 as f32, orig.1 as f32),
        _ => (orig.0 as f32 / sf, orig.1 as f32 / sf),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(w: u32, h: u32) -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(w, h, image::Rgba([10, 20, 30, 128]));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    fn reader(
        data: Vec<u8>,
        cap_helper: Option<u64>,
    ) -> impl Fn(u64) -> Result<(Vec<u8>, bool, u64), String> {
        move |max: u64| {
            let max = cap_helper.map_or(max, |c| max.min(c));
            let n = (data.len() as u64).min(max) as usize;
            Ok((data[..n].to_vec(), n < data.len(), data.len() as u64))
        }
    }

    #[test]
    fn dos_fases_leen_la_cabecera_y_luego_todo() {
        // PNG grande con ruido (no cabe en 64 KiB): pide primero la cabecera y luego el archivo completo.
        let mut img = image::RgbaImage::new(400, 300);
        for (i, p) in img.pixels_mut().enumerate() {
            *p = image::Rgba([(i * 7) as u8, (i * 13) as u8, (i * 31) as u8, 255]);
        }
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        let data = out.into_inner();
        assert!(data.len() > imgview::HEAD_BYTES);
        let calls = std::cell::RefCell::new(Vec::new());
        let r = reader(data.clone(), None);
        let read = |max: u64| {
            calls.borrow_mut().push(max);
            r(max)
        };
        let l = load_with(&read, ImgKind::Png, 1.0).unwrap();
        assert_eq!(*calls.borrow(), vec![imgview::HEAD_BYTES as u64, READ_CAP]);
        assert_eq!(
            (l.decoded.width(), l.decoded.height(), l.total),
            (400, 300, data.len() as u64)
        );
        assert_eq!(l.sha256, crate::filewatch::sha_hex(&data));
        // Pequeño: una sola lectura.
        calls.borrow_mut().clear();
        let small = png(8, 4);
        let r = reader(small, None);
        let read = |max: u64| {
            calls.borrow_mut().push(max);
            r(max)
        };
        load_with(&read, ImgKind::Png, 1.0).unwrap();
        assert_eq!(calls.borrow().len(), 1);
    }

    #[test]
    fn errores_claros_y_sin_segunda_lectura_si_es_enorme() {
        // .png con texto
        let e = load_with(
            &reader(b"hola, esto es texto\n".to_vec(), None),
            ImgKind::Png,
            1.0,
        )
        .unwrap_err();
        assert_eq!(
            e.to_string(),
            "No se puede mostrar esta imagen: el contenido no es PNG"
        );
        assert!(!e.too_large());
        // aunque no sea imagen, si se leyó entero queda su sello (la recarga no lo relee en cada foco)
        let (r, st) = load_stamped(&reader(b"hola".to_vec(), None), ImgKind::Png, 1.0);
        assert!(r.is_err());
        assert_eq!(st, Some((crate::filewatch::sha_hex(b"hola"), 4)));
        // PNG truncado
        let mut p = png(64, 64);
        p.truncate(p.len() / 2);
        let e = load_with(&reader(p, None), ImgKind::Png, 1.0).unwrap_err();
        assert!(
            e.to_string()
                .starts_with("No se puede mostrar esta imagen: "),
            "{e}"
        );
        // 60 MB declarados: se para tras la cabecera
        let calls = std::cell::Cell::new(0);
        let read = |_max: u64| {
            calls.set(calls.get() + 1);
            Ok((png(4, 4), true, 60 * 1024 * 1024))
        };
        let (r, st) = load_stamped(&read, ImgKind::Png, 1.0);
        let e = r.unwrap_err();
        assert!(
            e.too_large() && e.to_string().contains("demasiado grande"),
            "{e}"
        );
        assert_eq!((calls.get(), st), (1, None));
        // archivo vacío y error de E/S
        assert_eq!(
            load_with(&reader(Vec::new(), None), ImgKind::Png, 1.0).unwrap_err(),
            ImgFail::Img(ImgError::Empty)
        );
        let e = load_with(
            &|_| Err("no se pudo abrir x: denegado".into()),
            ImgKind::Png,
            1.0,
        )
        .unwrap_err();
        assert_eq!(
            e.to_string(),
            "No se puede mostrar esta imagen: no se pudo abrir x: denegado"
        );
    }

    #[test]
    fn un_helper_con_tope_viejo_da_un_mensaje_claro() {
        let mut img = image::RgbaImage::new(300, 300);
        for (i, p) in img.pixels_mut().enumerate() {
            *p = image::Rgba([(i * 7) as u8, (i * 3) as u8, 9, 255]);
        }
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        let data = out.into_inner();
        let e = load_with(&reader(data, Some(100 * 1024)), ImgKind::Png, 1.0).unwrap_err();
        assert!(
            matches!(e, ImgFail::ShortRead { .. }) && e.to_string().contains("install-helper.sh"),
            "{e}"
        );
    }

    #[test]
    fn svg_se_rasteriza_a_la_escala_del_monitor() {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"><rect width="20" height="10" fill="red"/></svg>"#;
        let l = load_with(&reader(svg.to_vec(), None), ImgKind::Svg, 1.5).unwrap();
        assert_eq!((l.decoded.width(), l.decoded.height()), (30, 15));
        assert_eq!(
            base_size(l.decoded.kind, (l.decoded.orig_w, l.decoded.orig_h), 1.5),
            (20.0, 10.0)
        );
        // ráster: 1 px original = 1 px de pantalla
        assert_eq!(base_size(ImgKind::Png, (300, 150), 1.5), (200.0, 100.0));
    }

    #[test]
    fn ajustar_no_amplia_y_centra() {
        let v = View::default();
        // imagen pequeña: 100 %, centrada
        let p = v.place((100.0, 50.0), (400.0, 300.0));
        assert_eq!((p.scale, p.left, p.top), (1.0, 150.0, 125.0));
        // imagen grande: cabe entera
        let p = v.place((2000.0, 1000.0), (400.0, 300.0));
        assert_eq!(p.scale, 0.2);
        assert_eq!((p.w, p.h, p.left, p.top), (400.0, 200.0, 0.0, 50.0));
        assert_eq!(v.percent((2000.0, 1000.0), (400.0, 300.0)), 20);
    }

    #[test]
    fn zoom_por_pasos_y_limites() {
        let (b, vp) = ((100.0, 100.0), (400.0, 400.0));
        let mut v = View::default();
        v.zoom_in(None, b, vp);
        assert_eq!(v.zoom, Zoom::Scale(1.25));
        for _ in 0..40 {
            v.zoom_in(None, b, vp);
        }
        assert_eq!(v.zoom, Zoom::Scale(ZOOM_MAX));
        for _ in 0..80 {
            v.zoom_out(None, b, vp);
        }
        assert_eq!(v.zoom, Zoom::Scale(ZOOM_MIN));
        v.fit();
        assert_eq!(v, View::default());
        // «Ajustar» por debajo del 10 %: alejar no lo «acerca» al 10 %
        let (big, small_vp) = ((10000.0, 10000.0), (500.0, 500.0));
        let mut v = View::default();
        assert!(v.scale(big, small_vp) < ZOOM_MIN);
        v.zoom_out(None, big, small_vp);
        assert_eq!(v.zoom, Zoom::Fit);
        v.zoom_in(None, big, small_vp);
        assert_eq!(v.zoom, Zoom::Scale(ZOOM_MIN));
    }

    #[test]
    fn el_zoom_mantiene_quieto_el_punto_del_cursor() {
        let (b, vp) = ((1000.0, 800.0), (400.0, 300.0));
        let mut v = View {
            zoom: Zoom::Scale(1.0),
            ox: 200.0,
            oy: 100.0,
        };
        let at = (100.0, 50.0);
        let before = v.place(b, vp);
        let img_pt = (
            (at.0 - before.left) / before.scale,
            (at.1 - before.top) / before.scale,
        );
        v.zoom_in(Some(at), b, vp);
        let after = v.place(b, vp);
        let img_pt2 = (
            (at.0 - after.left) / after.scale,
            (at.1 - after.top) / after.scale,
        );
        assert!(
            (img_pt.0 - img_pt2.0).abs() < 0.01 && (img_pt.1 - img_pt2.1).abs() < 0.01,
            "{img_pt:?} {img_pt2:?}"
        );
    }

    #[test]
    fn cien_por_cien_y_desplazamiento_acotado() {
        let (b, vp) = ((1000.0, 800.0), (400.0, 300.0));
        let mut v = View::default();
        v.actual(b, vp);
        assert_eq!(v.zoom, Zoom::Scale(1.0));
        // centrado: (1000-400)/2, (800-300)/2
        assert_eq!((v.ox, v.oy), (300.0, 250.0));
        v.pan(10_000.0, -10_000.0, b, vp);
        assert_eq!((v.ox, v.oy), (600.0, 0.0));
        assert_eq!(v.max_offset(b, vp), (600.0, 500.0));
        let p = v.place(b, vp);
        assert_eq!((p.left, p.top), (-600.0, 0.0));
        // recarga con una imagen más pequeña: el desplazamiento se acota y el modo se conserva
        v.clamp((500.0, 200.0), vp);
        assert_eq!((v.zoom, v.ox, v.oy), (Zoom::Scale(1.0), 100.0, 0.0));
    }
}
