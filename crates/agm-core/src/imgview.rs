//! Visor de imágenes, núcleo puro (story 73, FR-55/56, architecture §11.4, S145–S147, S159–S165, R38/R40).
//! Detecta el formato (extensión + firma), lee dimensiones de cabecera, aplica los límites (50 MB / 100 MP), decodifica
//! con `image 0.25` (solo png/jpeg/gif/webp/bmp/ico, `image::Limits` contra bombas) y rasteriza SVG con `resvg` sin
//! recursos externos (solo `data:` ráster). Sin E/S ni UI: los bytes los da el llamador (helper/`std::fs`) y el
//! resultado (`Decoded::bgra`, BGRA con alfa recto) lo convierte `agm-ui` en `RenderImage` (story 74). Todo corre en un
//! hilo de fondo; los pánicos de los decodificadores se capturan y se convierten en `ImgError::Panic`.
use std::fmt;
use std::io::Cursor;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, OnceLock};

use image::{DynamicImage, ImageDecoder, ImageError, ImageFormat, ImageReader, Limits, RgbaImage};
use resvg::tiny_skia;
use resvg::usvg;

/// Tope de archivo (S146).
pub const MAX_FILE_BYTES: u64 = 50 * 1024 * 1024;
/// Tope de píxeles decodificados (S146; R38: ≈ 400 MB transitorios en RGBA8).
pub const MAX_PIXELS: u64 = 100_000_000;
/// Bytes de la fase 1 (firma + cabecera + `total`).
pub const HEAD_BYTES: usize = 64 * 1024;
/// Tope de asignación del decodificador (`image::Limits::max_alloc`): 100 MP en RGBA8 + margen. Un PNG de 16 bits de
/// 100 MP (800 MB) se rechaza como «demasiado grande».
pub const MAX_ALLOC: u64 = 512 * 1024 * 1024;
/// Lado máximo que acepta el decodificador (estricto; 100 MP con proporciones extremas caben).
pub const MAX_DECODE_SIDE: u32 = 1 << 20;
/// Textura: lado máximo (bajo el atlas de 16384 de gpui) y píxeles máximos; por encima se reduce (S160).
pub const TEX_MAX_SIDE: u32 = 8192;
pub const TEX_MAX_PIXELS: u64 = 32_000_000;
/// SVG: tope de archivo, de lado rasterizado y ventana de detección (S160, S161).
pub const SVG_MAX_BYTES: u64 = 10 * 1024 * 1024;
pub const SVG_MAX_SIDE: u32 = 4096;
pub const SVG_SNIFF_BYTES: usize = 4096;
/// Imágenes `data:` dentro de un SVG: lado y píxeles máximos declarados (las decodifica tiny-skia/resvg sin límites).
pub const SVG_EMBED_MAX_SIDE: u32 = 4096;
pub const SVG_EMBED_MAX_PIXELS: u64 = 16_000_000;
/// Nodos XML máximos al parsear un SVG (usvg ya corta a 1 M en su árbol).
pub const SVG_MAX_XML_NODES: u32 = 1_000_000;
/// Presupuesto de filtros SVG (R40): coste estimado en ns de CPU (calibrado en release: `feMorphology` de radio 50
/// sobre 1024² tardaba ~43 s). Por encima se rechaza el SVG antes de rasterizar, porque resvg no se puede abortar.
pub const SVG_FILTER_BUDGET_NS: f64 = 3.0e9;
/// Región máxima de un filtro en píxeles de lienzo (resvg crea un `Pixmap` de ese tamaño por resultado intermedio).
pub const SVG_FILTER_MAX_REGION: f64 = 32.0e6;

/// Formato soportado (S145).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ImgKind {
    Png,
    Jpeg,
    Gif,
    Webp,
    Bmp,
    Ico,
    Svg,
}

impl ImgKind {
    /// Nombre para mensajes («el contenido no es PNG»).
    pub fn label(self) -> &'static str {
        match self {
            ImgKind::Png => "PNG",
            ImgKind::Jpeg => "JPEG",
            ImgKind::Gif => "GIF",
            ImgKind::Webp => "WebP",
            ImgKind::Bmp => "BMP",
            ImgKind::Ico => "ICO",
            ImgKind::Svg => "SVG",
        }
    }

    fn format(self) -> Option<ImageFormat> {
        Some(match self {
            ImgKind::Png => ImageFormat::Png,
            ImgKind::Jpeg => ImageFormat::Jpeg,
            ImgKind::Gif => ImageFormat::Gif,
            ImgKind::Webp => ImageFormat::WebP,
            ImgKind::Bmp => ImageFormat::Bmp,
            ImgKind::Ico => ImageFormat::Ico,
            ImgKind::Svg => return None,
        })
    }

    fn from_format(f: ImageFormat) -> Option<ImgKind> {
        Some(match f {
            ImageFormat::Png => ImgKind::Png,
            ImageFormat::Jpeg => ImgKind::Jpeg,
            ImageFormat::Gif => ImgKind::Gif,
            ImageFormat::WebP => ImgKind::Webp,
            ImageFormat::Bmp => ImgKind::Bmp,
            ImageFormat::Ico => ImgKind::Ico,
            _ => return None,
        })
    }
}

/// Extensión (sin punto, o ruta/nombre completo) ⇒ formato soportado, sin distinguir mayúsculas. tif/tiff/avif y el
/// resto ⇒ `None` (se abren como hoy, binario; S164).
pub fn kind_of(name_or_ext: &str) -> Option<ImgKind> {
    let ext = match name_or_ext.rsplit_once('.') {
        Some((_, e)) => e,
        None => name_or_ext,
    };
    Some(match ext.to_ascii_lowercase().as_str() {
        "png" => ImgKind::Png,
        "jpg" | "jpeg" => ImgKind::Jpeg,
        "gif" => ImgKind::Gif,
        "webp" => ImgKind::Webp,
        "bmp" => ImgKind::Bmp,
        "ico" => ImgKind::Ico,
        "svg" => ImgKind::Svg,
        _ => return None,
    })
}

/// Motivo tipado de `check_limits`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LimitReason {
    /// Archivo mayor que el tope (bytes, tope).
    FileBytes { total: u64, max: u64 },
    /// Más píxeles que el tope (ancho, alto, tope).
    Pixels { w: u32, h: u32, max: u64 },
    /// El decodificador necesitaría más memoria que `MAX_ALLOC` (p. ej. 16 bits por canal).
    Alloc,
}

/// Error tipado; `Display` da el mensaje para el usuario «No se puede mostrar esta imagen: …».
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImgError {
    /// Archivo vacío.
    Empty,
    /// El contenido no es ninguna imagen soportada (se esperaba la de la extensión).
    NotImage { expected: ImgKind },
    /// Firma de un formato de imagen no soportado (TIFF, AVIF…).
    Unsupported { format: String },
    /// Archivo cortado antes de tiempo.
    Truncated,
    /// Datos inválidos (detalle técnico breve).
    Corrupt(String),
    /// Supera un límite (S146/S160).
    TooLarge(LimitReason),
    /// SVG que no se puede interpretar.
    SvgInvalid(String),
    /// SVG con filtros demasiado costosos o regiones de filtro enormes (R40).
    SvgTooComplex,
    /// Pánico capturado en el decodificador.
    Panic,
}

/// Tamaño legible en español («1,2 MB»).
pub fn human_bytes(n: u64) -> String {
    const KB: f64 = 1024.0;
    let f = n as f64;
    let (v, u) = if f < KB {
        return format!("{n} B");
    } else if f < KB * KB {
        (f / KB, "KB")
    } else if f < KB * KB * KB {
        (f / (KB * KB), "MB")
    } else {
        (f / (KB * KB * KB), "GB")
    };
    format!("{v:.1} {u}").replace('.', ",")
}

impl fmt::Display for ImgError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("No se puede mostrar esta imagen: ")?;
        match self {
            ImgError::Empty => f.write_str("el archivo está vacío"),
            ImgError::NotImage { expected } => write!(f, "el contenido no es {}", expected.label()),
            ImgError::Unsupported { format } => write!(f, "formato {format} no soportado"),
            ImgError::Truncated => f.write_str("el archivo está truncado (incompleto)"),
            ImgError::Corrupt(d) => write!(f, "el archivo está dañado ({d})"),
            ImgError::TooLarge(LimitReason::FileBytes { total, max }) => write!(
                f,
                "es demasiado grande ({}; el máximo es {})",
                human_bytes(*total),
                human_bytes(*max)
            ),
            ImgError::TooLarge(LimitReason::Pixels { w, h, max }) => {
                let mp = format!("{:.1}", (*w as f64) * (*h as f64) / 1e6).replace('.', ",");
                write!(
                    f,
                    "es demasiado grande ({w}×{h} = {mp} megapíxeles; el máximo es {} megapíxeles)",
                    max / 1_000_000
                )
            }
            ImgError::TooLarge(LimitReason::Alloc) => {
                f.write_str("necesita demasiada memoria para decodificarse")
            }
            ImgError::SvgInvalid(d) => write!(f, "SVG no válido ({d})"),
            ImgError::SvgTooComplex => {
                f.write_str("el SVG es demasiado costoso de dibujar (filtros)")
            }
            ImgError::Panic => f.write_str("el decodificador falló de forma inesperada"),
        }
    }
}

impl std::error::Error for ImgError {}

/// Límites S146 sobre `total` (bytes del archivo) y dimensiones de cabecera, sin decodificar.
pub fn check_limits(total: u64, w: u32, h: u32) -> Result<(), ImgError> {
    if total > MAX_FILE_BYTES {
        return Err(ImgError::TooLarge(LimitReason::FileBytes {
            total,
            max: MAX_FILE_BYTES,
        }));
    }
    if (w as u64) * (h as u64) > MAX_PIXELS {
        return Err(ImgError::TooLarge(LimitReason::Pixels {
            w,
            h,
            max: MAX_PIXELS,
        }));
    }
    Ok(())
}

/// `<svg` en los primeros 4 KiB tras BOM, prólogo XML, comentarios, DOCTYPE o instrucciones de proceso.
pub fn looks_like_svg(head: &[u8]) -> bool {
    let b = &head[..head.len().min(SVG_SNIFF_BYTES)];
    let b = b.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(b);
    let mut i = 0;
    loop {
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let rest = &b[i..];
        if rest.starts_with(b"<?") {
            match find(rest, b"?>") {
                Some(p) => i += p + 2,
                None => return false,
            }
        } else if rest.starts_with(b"<!--") {
            match find(&rest[4..], b"-->") {
                Some(p) => i += 4 + p + 3,
                None => return false,
            }
        } else if rest.starts_with(b"<!") {
            // DOCTYPE, con posible subconjunto interno [...].
            let mut depth = 0i32;
            let mut j = 2;
            loop {
                match rest.get(j) {
                    None => return false,
                    Some(b'[') => depth += 1,
                    Some(b']') => depth -= 1,
                    Some(b'>') if depth <= 0 => break,
                    _ => {}
                }
                j += 1;
            }
            i += j + 1;
        } else {
            return rest.starts_with(b"<svg")
                && matches!(rest.get(4), Some(c) if c.is_ascii_whitespace() || *c == b'>' || *c == b'/');
        }
    }
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// Resuelve el formato real: la firma manda (otro formato soportado ⇒ ese); firma de imagen no soportada ⇒
/// `Unsupported`; sin firma reconocible ⇒ `NotImage` con el formato esperado por la extensión.
pub fn resolve_kind(ext_kind: ImgKind, head: &[u8]) -> Result<ImgKind, ImgError> {
    if head.is_empty() {
        return Err(ImgError::Empty);
    }
    if let Ok(fmt) = image::guess_format(head) {
        return match ImgKind::from_format(fmt) {
            Some(k) => Ok(k),
            None => Err(ImgError::Unsupported {
                format: format!("{fmt:?}").to_uppercase(),
            }),
        };
    }
    if head.starts_with(&[0x1F, 0x8B]) && ext_kind == ImgKind::Svg {
        // SVGZ: no se descomprime (bomba de gzip sin tope en usvg).
        return Err(ImgError::Unsupported {
            format: "SVGZ (comprimido)".into(),
        });
    }
    if looks_like_svg(head) {
        return Ok(ImgKind::Svg);
    }
    Err(ImgError::NotImage { expected: ext_kind })
}

/// Resultado de la fase 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub kind: ImgKind,
    /// Dimensiones de cabecera; `None` si no caben en `head` (se comprueban otra vez al decodificar) o si es SVG.
    pub dims: Option<(u32, u32)>,
    pub total: u64,
}

/// Fase 1 (architecture §11.4): con los primeros `HEAD_BYTES` y el tamaño total, formato + dimensiones + límites,
/// sin decodificar ni asignar en proporción a lo declarado.
pub fn header(ext_kind: ImgKind, head: &[u8], total: u64) -> Result<Header, ImgError> {
    if total == 0 {
        return Err(ImgError::Empty);
    }
    let kind = resolve_kind(ext_kind, head)?;
    if kind == ImgKind::Svg {
        if total > SVG_MAX_BYTES {
            return Err(ImgError::TooLarge(LimitReason::FileBytes {
                total,
                max: SVG_MAX_BYTES,
            }));
        }
        return Ok(Header {
            kind,
            dims: None,
            total,
        });
    }
    check_limits(total, 0, 0)?;
    let complete = head.len() as u64 >= total;
    let dims = match guarded(|| dimensions(kind, head)) {
        Ok(d) => Some(d),
        // Cabecera más allá de los 64 KiB (EXIF grande, ICO con entradas al final…): se decide en la fase 2.
        Err(_) if !complete => None,
        Err(e) => return Err(e),
    };
    if let Some((w, h)) = dims {
        check_limits(total, w, h)?;
    }
    Ok(Header { kind, dims, total })
}

fn limits() -> Limits {
    let mut l = Limits::default();
    l.max_image_width = Some(MAX_DECODE_SIDE);
    l.max_image_height = Some(MAX_DECODE_SIDE);
    l.max_alloc = Some(MAX_ALLOC);
    l
}

fn reader(kind: ImgKind, bytes: &[u8]) -> ImageReader<Cursor<&[u8]>> {
    let mut r =
        ImageReader::with_format(Cursor::new(bytes), kind.format().expect("formato ráster"));
    r.limits(limits());
    r
}

fn dimensions(kind: ImgKind, bytes: &[u8]) -> Result<(u32, u32), ImgError> {
    reader(kind, bytes).into_dimensions().map_err(map_err)
}

fn map_err(e: ImageError) -> ImgError {
    match e {
        ImageError::Limits(_) => ImgError::TooLarge(LimitReason::Alloc),
        ImageError::IoError(io) if io.kind() == std::io::ErrorKind::UnexpectedEof => {
            ImgError::Truncated
        }
        ImageError::Unsupported(u) => ImgError::Unsupported {
            format: u.to_string(),
        },
        other => {
            let s = other.to_string();
            let low = s.to_ascii_lowercase();
            if low.contains("eof")
                || low.contains("unexpected end")
                || low.contains("truncat")
                || low.contains("no more data")
            {
                ImgError::Truncated
            } else {
                ImgError::Corrupt(s.chars().take(160).collect())
            }
        }
    }
}

fn guarded<T>(f: impl FnOnce() -> Result<T, ImgError>) -> Result<T, ImgError> {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or(Err(ImgError::Panic))
}

/// Imagen lista para la textura: BGRA8 con alfa recto (lo que espera `RenderImage::new(Frame)` de gpui).
#[derive(Clone, Debug, PartialEq)]
pub struct Decoded {
    pub kind: ImgKind,
    /// Píxeles en orden B, G, R, A (el tipo es `RgbaImage` solo por el contenedor de `image`).
    pub bgra: RgbaImage,
    /// Dimensiones originales (cabecera; en SVG, tamaño intrínseco redondeado).
    pub orig_w: u32,
    pub orig_h: u32,
    /// Se redujo por los topes de textura (lado/MP) o del SVG.
    pub downscaled: bool,
}

impl Decoded {
    pub fn width(&self) -> u32 {
        self.bgra.width()
    }
    pub fn height(&self) -> u32 {
        self.bgra.height()
    }
    /// «mostrada a W×H» si se redujo.
    pub fn shown_note(&self) -> Option<String> {
        self.downscaled
            .then(|| format!("mostrada a {}×{}", self.width(), self.height()))
    }
}

/// Topes de textura (parámetro para poder probar la reducción con imágenes pequeñas).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TexCaps {
    pub max_side: u32,
    pub max_pixels: u64,
}

impl Default for TexCaps {
    fn default() -> Self {
        TexCaps {
            max_side: TEX_MAX_SIDE,
            max_pixels: TEX_MAX_PIXELS,
        }
    }
}

/// Tamaño de destino que conserva la proporción y cumple los topes; `None` si ya cabe.
pub fn fit_size(w: u32, h: u32, caps: TexCaps) -> Option<(u32, u32)> {
    let px = (w as u64) * (h as u64);
    if w <= caps.max_side && h <= caps.max_side && px <= caps.max_pixels {
        return None;
    }
    let mut s = (caps.max_side as f64 / w.max(h) as f64).min(1.0);
    if px > caps.max_pixels {
        s = s.min((caps.max_pixels as f64 / px as f64).sqrt());
    }
    let mut nw = ((w as f64 * s).floor() as u32).max(1);
    let mut nh = ((h as f64 * s).floor() as u32).max(1);
    while (nw as u64) * (nh as u64) > caps.max_pixels && (nw > 1 || nh > 1) {
        // Redondeo de frontera: recorta 1 px del lado mayor.
        if nw >= nh {
            nw -= 1;
        } else {
            nh -= 1;
        }
    }
    Some((nw.min(caps.max_side), nh.min(caps.max_side)))
}

/// Fase 2: decodifica un ráster completo (o un SVG con escala 1) con los topes por defecto.
pub fn decode(ext_kind: ImgKind, bytes: &[u8]) -> Result<Decoded, ImgError> {
    decode_with(ext_kind, bytes, TexCaps::default())
}

/// `decode` con topes de textura explícitos.
pub fn decode_with(ext_kind: ImgKind, bytes: &[u8], caps: TexCaps) -> Result<Decoded, ImgError> {
    let kind = resolve_kind(ext_kind, bytes)?;
    if kind == ImgKind::Svg {
        return decode_svg(bytes, 1.0);
    }
    guarded(|| decode_raster(kind, bytes, caps))
}

fn decode_raster(kind: ImgKind, bytes: &[u8], caps: TexCaps) -> Result<Decoded, ImgError> {
    let total = bytes.len() as u64;
    check_limits(total, 0, 0)?;
    // GIF y WebP animados: el decodificador estático de `image` entrega el primer fotograma. ICO: `IcoDecoder` elige
    // la entrada mayor (S165).
    let mut dec = reader(kind, bytes).into_decoder().map_err(map_err)?;
    let (w, h) = dec.dimensions();
    check_limits(total, w, h)?;
    if dec.total_bytes() > MAX_ALLOC {
        return Err(ImgError::TooLarge(LimitReason::Alloc));
    }
    let orientation = dec
        .orientation()
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = DynamicImage::from_decoder(dec).map_err(map_err)?;
    img.apply_orientation(orientation);
    let (ow, oh) = (img.width(), img.height());
    let mut downscaled = false;
    if let Some((nw, nh)) = fit_size(ow, oh, caps) {
        // R38 (story 75): reducción por promedio de área (`thumbnail`) ANTES de pasar a RGBA. `resize(Triangle)` sobre el
        // RGBA completo creaba un intermedio en f32 (ancho original × alto nuevo × 16 B ≈ 0,9 GB con 100 MP) y el pico de
        // memoria privada llegaba a ~1,6 GB; así queda en ≈ decodificada + reducida (~0,5 GB con 100 MP RGB).
        img = img.thumbnail_exact(nw, nh);
        downscaled = true;
    }
    let mut rgba = match img {
        DynamicImage::ImageRgba8(b) => b,
        other => other.into_rgba8(),
    };
    for p in rgba.as_chunks_mut::<4>().0 {
        p.swap(0, 2);
    }
    Ok(Decoded {
        kind,
        bgra: rgba,
        orig_w: w,
        orig_h: h,
        downscaled,
    })
}

// ---------------------------------------------------------------- SVG seguro (S161, R40)

static FONTDB: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();

/// `fontdb` del sistema, cargado una sola vez (bloquea al primero que lo pida).
pub fn system_fonts() -> Arc<usvg::fontdb::Database> {
    FONTDB
        .get_or_init(|| {
            let mut db = usvg::fontdb::Database::new();
            db.load_system_fonts();
            Arc::new(db)
        })
        .clone()
}

/// Lanza la carga perezosa de fuentes en segundo plano (para que el primer SVG no la pague en su tiempo).
pub fn preload_fonts() {
    if FONTDB.get().is_none() {
        let _ = std::thread::Builder::new()
            .name("agm-svg-fonts".into())
            .spawn(|| {
                let _ = system_fonts();
            });
    }
}

/// `data:` ráster dentro del SVG ⇒ solo png/jpeg/gif/webp con dimensiones razonables. Nada de SVG anidado.
fn embedded_kind(mime: &str, data: Arc<Vec<u8>>) -> Option<usvg::ImageKind> {
    let kind = match mime {
        "image/png" => ImgKind::Png,
        "image/jpeg" | "image/jpg" => ImgKind::Jpeg,
        "image/gif" => ImgKind::Gif,
        "image/webp" => ImgKind::Webp,
        "text/plain" | "" => ImgKind::from_format(image::guess_format(&data).ok()?)?,
        _ => return None,
    };
    // La firma debe coincidir con el tipo declarado.
    if image::guess_format(&data)
        .ok()
        .and_then(ImgKind::from_format)
        != Some(kind)
    {
        return None;
    }
    let (w, h) = guarded(|| dimensions(kind, &data)).ok()?;
    if w > SVG_EMBED_MAX_SIDE
        || h > SVG_EMBED_MAX_SIDE
        || (w as u64) * (h as u64) > SVG_EMBED_MAX_PIXELS
    {
        return None;
    }
    Some(match kind {
        ImgKind::Png => usvg::ImageKind::PNG(data),
        ImgKind::Jpeg => usvg::ImageKind::JPEG(data),
        ImgKind::Gif => usvg::ImageKind::GIF(data),
        ImgKind::Webp => usvg::ImageKind::WEBP(data),
        _ => return None,
    })
}

fn svg_options(fontdb: Arc<usvg::fontdb::Database>) -> usvg::Options<'static> {
    usvg::Options {
        resources_dir: None,
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: Box::new(|mime, data, _| embedded_kind(mime, data)),
            // Rutas, `file://`, `http(s)://`…: nunca.
            resolve_string: Box::new(|_, _| None),
        },
        fontdb,
        ..usvg::Options::default()
    }
}

/// Rasteriza un SVG al tamaño intrínseco × `scale` (escala del monitor), con lado ≤ `SVG_MAX_SIDE`, usando las fuentes
/// del sistema.
pub fn decode_svg(bytes: &[u8], scale: f32) -> Result<Decoded, ImgError> {
    decode_svg_with(bytes, scale, None)
}

/// `decode_svg` con una base de fuentes explícita (`None` = fuentes del sistema, perezosas).
pub fn decode_svg_with(
    bytes: &[u8],
    scale: f32,
    fontdb: Option<Arc<usvg::fontdb::Database>>,
) -> Result<Decoded, ImgError> {
    if bytes.is_empty() {
        return Err(ImgError::Empty);
    }
    let total = bytes.len() as u64;
    if total > SVG_MAX_BYTES {
        return Err(ImgError::TooLarge(LimitReason::FileBytes {
            total,
            max: SVG_MAX_BYTES,
        }));
    }
    if !looks_like_svg(bytes) {
        return Err(ImgError::NotImage {
            expected: ImgKind::Svg,
        });
    }
    let text =
        std::str::from_utf8(bytes).map_err(|_| ImgError::SvgInvalid("no es UTF-8".into()))?;
    let scale = if scale.is_finite() && scale > 0.0 {
        scale.min(8.0)
    } else {
        1.0
    };
    guarded(|| {
        let xml_opt = usvg::roxmltree::ParsingOptions {
            allow_dtd: true,
            nodes_limit: SVG_MAX_XML_NODES,
            // Sin resolvedor: las entidades externas (`SYSTEM "file:///…"`) no se cargan.
            entity_resolver: None,
        };
        let doc = usvg::roxmltree::Document::parse_with_options(text, xml_opt)
            .map_err(|e| ImgError::SvgInvalid(e.to_string()))?;
        let opt = svg_options(fontdb.unwrap_or_else(system_fonts));
        let tree = usvg::Tree::from_xmltree(&doc, &opt)
            .map_err(|e| ImgError::SvgInvalid(e.to_string()))?;
        drop(doc);
        let size = tree.size();
        let (iw, ih) = (size.width(), size.height());
        let orig_w = iw.round().clamp(1.0, u32::MAX as f32) as u32;
        let orig_h = ih.round().clamp(1.0, u32::MAX as f32) as u32;
        let (want_w, want_h) = ((iw * scale).max(1.0), (ih * scale).max(1.0));
        let cap = SVG_MAX_SIDE as f32;
        let k = (cap / want_w.max(want_h)).min(1.0);
        let downscaled = k < 1.0;
        let pw = ((want_w * k).round() as u32).clamp(1, SVG_MAX_SIDE);
        let ph = ((want_h * k).round() as u32).clamp(1, SVG_MAX_SIDE);
        let mut pixmap = tiny_skia::Pixmap::new(pw, ph)
            .ok_or_else(|| ImgError::SvgInvalid("tamaño nulo".into()))?;
        let tf = tiny_skia::Transform::from_scale(pw as f32 / iw, ph as f32 / ih);
        if !filters_within_budget(tree.root(), tf) {
            return Err(ImgError::SvgTooComplex);
        }
        resvg::render(&tree, tf, &mut pixmap.as_mut());
        // tiny-skia: RGBA premultiplicado ⇒ BGRA con alfa recto.
        let mut out = Vec::with_capacity((pw * ph * 4) as usize);
        for p in pixmap.pixels() {
            let c = p.demultiply();
            out.extend_from_slice(&[c.blue(), c.green(), c.red(), c.alpha()]);
        }
        let bgra =
            RgbaImage::from_raw(pw, ph, out).ok_or_else(|| ImgError::SvgInvalid("búfer".into()))?;
        Ok(Decoded {
            kind: ImgKind::Svg,
            bgra,
            orig_w,
            orig_h,
            downscaled,
        })
    })
}

/// Coste estimado (ns) de los filtros del árbol con la transformación de lienzo `base`, y si alguna región excede
/// `SVG_FILTER_MAX_REGION`. Recorre grupos y sub-raíces (máscaras, recortes, patrones, `feImage`).
fn filters_within_budget(root: &usvg::Group, base: tiny_skia::Transform) -> bool {
    fn walk(g: &usvg::Group, base: tiny_skia::Transform, acc: &mut f64, region_ok: &mut bool) {
        if !g.filters().is_empty() {
            let ts = base.pre_concat(g.abs_transform());
            let (sx, sy) = ts.get_scale();
            for f in g.filters() {
                let area = |r: usvg::NonZeroRect| -> f64 {
                    r.transform(ts)
                        .map_or(0.0, |r| r.width() as f64 * r.height() as f64)
                };
                let region = area(f.rect());
                if !region.is_finite() || region > SVG_FILTER_MAX_REGION {
                    *region_ok = false;
                }
                for p in f.primitives() {
                    use usvg::filter::Kind;
                    let a = area(p.rect()).min(region).max(1.0);
                    let per_px = match p.kind() {
                        Kind::Morphology(m) => {
                            let rx = (m.radius_x().get() * sx).abs() as f64;
                            let ry = (m.radius_y().get() * sy).abs() as f64;
                            (2.0 * rx + 1.0) * (2.0 * ry + 1.0) + 20.0
                        }
                        Kind::ConvolveMatrix(c) => {
                            (c.matrix().columns() as f64) * (c.matrix().rows() as f64) * 4.0 + 20.0
                        }
                        Kind::Turbulence(t) => 60.0 * (t.num_octaves().max(1) as f64),
                        Kind::GaussianBlur(_) | Kind::DropShadow(_) => 150.0,
                        Kind::DiffuseLighting(_) | Kind::SpecularLighting(_) => 150.0,
                        _ => 30.0,
                    };
                    *acc += a * per_px;
                }
            }
        }
        for child in g.children() {
            if let usvg::Node::Group(cg) = child {
                walk(cg, base, acc, region_ok);
            }
            child.subroots(|sg| walk(sg, base, acc, region_ok));
        }
    }
    let mut acc = 0.0;
    let mut region_ok = true;
    walk(root, base, &mut acc, &mut region_ok);
    region_ok && acc.is_finite() && acc <= SVG_FILTER_BUDGET_NS
}

#[cfg(test)]
mod tests;
