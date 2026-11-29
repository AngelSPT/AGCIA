//! Tests de `imgview` (story 73). Muestras pequeñas en `tests/fixtures/img` (generadas con Pillow, < 1 KB cada una) y
//! casos hostiles construidos aquí.
use super::*;
use std::io::Write as _;
use std::time::{Duration, Instant};

fn fx(name: &str) -> Vec<u8> {
    let p = format!("{}/tests/fixtures/img/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&p).unwrap_or_else(|e| panic!("{p}: {e}"))
}

/// BGRA del píxel (x, y).
fn px(d: &Decoded, x: u32, y: u32) -> [u8; 4] {
    d.bgra.get_pixel(x, y).0
}

const RED: [u8; 4] = [0, 0, 255, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [255, 0, 0, 255];

fn near(a: [u8; 4], b: [u8; 4], tol: u8) -> bool {
    a.iter().zip(b.iter()).all(|(x, y)| x.abs_diff(*y) <= tol)
}

fn no_fonts() -> Option<Arc<usvg::fontdb::Database>> {
    Some(Arc::new(usvg::fontdb::Database::new()))
}

fn svg(src: &str) -> Result<Decoded, ImgError> {
    decode_svg_with(src.as_bytes(), 1.0, no_fonts())
}

fn all_transparent(d: &Decoded) -> bool {
    d.bgra.pixels().all(|p| p.0[3] == 0)
}

// ------------------------------------------------------------------ PNG artesanales (cabeceras mentirosas)

fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
    }
    !c
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let mut body = kind.to_vec();
    body.extend_from_slice(data);
    out.extend_from_slice(&body);
    out.extend_from_slice(&crc32(&body).to_be_bytes());
}

/// PNG con IHDR válido que declara `w×h` (profundidad `depth`, RGBA) y un IDAT minúsculo: nada que respalde lo declarado.
fn lying_png(w: u32, h: u32, depth: u8) -> Vec<u8> {
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[depth, 6, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(
        &mut out,
        b"IDAT",
        &[0x78, 0x9C, 0x03, 0x00, 0x00, 0x00, 0x00, 0x01],
    );
    chunk(&mut out, b"IEND", &[]);
    out
}

fn png_of(w: u32, h: u32, c: [u8; 4]) -> Vec<u8> {
    let img = RgbaImage::from_pixel(w, h, image::Rgba(c));
    let mut v = Vec::new();
    DynamicImage::ImageRgba8(img)
        .write_to(&mut Cursor::new(&mut v), ImageFormat::Png)
        .unwrap();
    v
}

fn b64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::new();
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= c.len() {
                s.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                s.push('=');
            }
        }
    }
    s
}

// ------------------------------------------------------------------ detección

#[test]
fn kind_of_ext_sin_mayusculas_y_no_soportados() {
    assert_eq!(kind_of("png"), Some(ImgKind::Png));
    assert_eq!(kind_of("FOTO.JPG"), Some(ImgKind::Jpeg));
    assert_eq!(kind_of("a/b.c/x.JpEg"), Some(ImgKind::Jpeg));
    assert_eq!(kind_of("icono.Ico"), Some(ImgKind::Ico));
    assert_eq!(kind_of("logo.SVG"), Some(ImgKind::Svg));
    for e in ["gif", "webp", "bmp"] {
        assert!(kind_of(e).is_some(), "{e}");
    }
    for e in [
        "x.tif", "x.TIFF", "x.avif", "x.heic", "x.psd", "x.txt", "sinext",
    ] {
        assert_eq!(kind_of(e), None, "{e}");
    }
}

#[test]
fn svg_se_detecta_tras_bom_prologo_comentario_y_doctype() {
    assert!(looks_like_svg(b"<svg xmlns='x'/>"));
    assert!(looks_like_svg(
        b"\xEF\xBB\xBF  <?xml version='1.0'?>\n<!-- c -->\n<!DOCTYPE svg [ <!ENTITY a 'b'> ]>\n<svg>"
    ));
    assert!(!looks_like_svg(b"<svgx>"));
    assert!(!looks_like_svg(b"<html><svg></svg></html>"));
    // Más allá de los 4 KiB no cuenta.
    let mut late = b"<!--".to_vec();
    late.extend(std::iter::repeat_n(b'a', 5000));
    late.extend_from_slice(b"--><svg>");
    assert!(!looks_like_svg(&late));
}

#[test]
fn la_firma_manda_sobre_la_extension() {
    let png = fx("alpha.png");
    assert_eq!(resolve_kind(ImgKind::Jpeg, &png), Ok(ImgKind::Png));
    assert_eq!(
        resolve_kind(ImgKind::Png, &fx("blue.jpg")),
        Ok(ImgKind::Jpeg)
    );
    assert_eq!(
        resolve_kind(ImgKind::Png, &fx("sample.svg")),
        Ok(ImgKind::Svg)
    );
    assert_eq!(
        resolve_kind(ImgKind::Svg, &fx("anim.gif")),
        Ok(ImgKind::Gif)
    );
    // Un .jpg que es PNG se decodifica como PNG.
    let d = decode(ImgKind::Jpeg, &png).unwrap();
    assert_eq!((d.kind, d.width(), d.height()), (ImgKind::Png, 4, 3));
    // Un .png que es SVG se rasteriza.
    let d = decode(ImgKind::Png, &fx("sample.svg"));
    assert_eq!(d.map(|d| d.kind), Ok(ImgKind::Svg));
}

#[test]
fn tiff_y_avif_por_firma_no_soportados() {
    let e = resolve_kind(ImgKind::Png, &fx("tiny.tif")).unwrap_err();
    assert_eq!(
        e,
        ImgError::Unsupported {
            format: "TIFF".into()
        }
    );
    assert!(e.to_string().contains("TIFF no soportado"), "{e}");
    let avif = b"\0\0\0\x1cftypavif\0\0\0\0avifmif1miaf";
    assert!(matches!(
        resolve_kind(ImgKind::Png, avif),
        Err(ImgError::Unsupported { .. })
    ));
    assert!(matches!(
        decode(ImgKind::Png, &fx("tiny.tif")),
        Err(ImgError::Unsupported { .. })
    ));
}

// ------------------------------------------------------------------ cada formato: cabecera + píxeles

#[test]
fn png_con_transparencia() {
    let b = fx("alpha.png");
    let h = header(ImgKind::Png, &b, b.len() as u64).unwrap();
    assert_eq!((h.kind, h.dims), (ImgKind::Png, Some((4, 3))));
    let d = decode(ImgKind::Png, &b).unwrap();
    assert_eq!(
        (d.width(), d.height(), d.orig_w, d.orig_h, d.downscaled),
        (4, 3, 4, 3, false)
    );
    assert_eq!(px(&d, 0, 0), RED);
    assert_eq!(px(&d, 1, 0)[3], 0);
    assert_eq!(px(&d, 2, 0), GREEN);
    assert_eq!(px(&d, 3, 2), GREEN);
    assert_eq!(d.shown_note(), None);
}

#[test]
fn jpeg() {
    let b = fx("blue.jpg");
    assert_eq!(
        header(ImgKind::Jpeg, &b, b.len() as u64).unwrap().dims,
        Some((8, 8))
    );
    let d = decode(ImgKind::Jpeg, &b).unwrap();
    assert_eq!((d.width(), d.height()), (8, 8));
    assert!(near(px(&d, 4, 4), BLUE, 6), "{:?}", px(&d, 4, 4));
}

#[test]
fn gif_animado_primer_fotograma() {
    let b = fx("anim.gif");
    assert_eq!(
        header(ImgKind::Gif, &b, b.len() as u64).unwrap().dims,
        Some((4, 4))
    );
    let d = decode(ImgKind::Gif, &b).unwrap();
    assert_eq!((d.width(), d.height()), (4, 4));
    assert_eq!(
        px(&d, 0, 0),
        RED,
        "primer fotograma (rojo), no el segundo (azul)"
    );
    assert_eq!(px(&d, 3, 3), RED);
}

#[test]
fn webp_con_transparencia_y_animado() {
    let b = fx("alpha.webp");
    assert_eq!(
        header(ImgKind::Webp, &b, b.len() as u64).unwrap().dims,
        Some((4, 3))
    );
    let d = decode(ImgKind::Webp, &b).unwrap();
    assert_eq!(px(&d, 0, 0), RED);
    assert_eq!(px(&d, 1, 0)[3], 0);
    assert_eq!(px(&d, 2, 1), GREEN);

    let b = fx("anim.webp");
    let d = decode(ImgKind::Webp, &b).unwrap();
    assert_eq!((d.width(), d.height()), (4, 4));
    assert_eq!(px(&d, 0, 0), RED, "primer fotograma");
    assert_eq!(px(&d, 3, 3)[3], 0, "transparencia del primer fotograma");
}

#[test]
fn bmp() {
    let b = fx("green.bmp");
    assert_eq!(
        header(ImgKind::Bmp, &b, b.len() as u64).unwrap().dims,
        Some((5, 2))
    );
    let d = decode(ImgKind::Bmp, &b).unwrap();
    assert_eq!((d.width(), d.height()), (5, 2));
    assert_eq!(px(&d, 4, 1), GREEN);
}

#[test]
fn ico_entrada_mayor() {
    // Dos entradas: 16×16 azul (primera) y 32×32 roja.
    let b = fx("multi.ico");
    assert_eq!(
        header(ImgKind::Ico, &b, b.len() as u64).unwrap().dims,
        Some((32, 32))
    );
    let d = decode(ImgKind::Ico, &b).unwrap();
    assert_eq!((d.width(), d.height()), (32, 32));
    assert_eq!(px(&d, 0, 0), RED);
}

#[test]
fn svg_muestra_y_escala() {
    let b = fx("sample.svg");
    let h = header(ImgKind::Svg, &b, b.len() as u64).unwrap();
    assert_eq!((h.kind, h.dims), (ImgKind::Svg, None));
    let d = decode_svg_with(&b, 1.0, no_fonts()).unwrap();
    assert_eq!(
        (d.width(), d.height(), d.orig_w, d.orig_h),
        (20, 10, 20, 10)
    );
    assert_eq!(px(&d, 2, 5), RED);
    assert_eq!(px(&d, 15, 5)[3], 0);
    let d = decode_svg_with(&b, 2.0, no_fonts()).unwrap();
    assert_eq!(
        (d.width(), d.height(), d.orig_w, d.downscaled),
        (40, 20, 20, false)
    );
    assert_eq!(px(&d, 5, 10), RED);
}

// ------------------------------------------------------------------ errores (FR-56 AC2)

#[test]
fn png_truncado_texto_y_vacio_dan_error_tipado() {
    // PNG real algo mayor, cortado a mitad del IDAT.
    let mut big = Vec::new();
    let img = RgbaImage::from_fn(64, 64, |x, y| {
        image::Rgba([(x * 4) as u8, (y * 4) as u8, (x ^ y) as u8, 255])
    });
    DynamicImage::ImageRgba8(img)
        .write_to(&mut Cursor::new(&mut big), ImageFormat::Png)
        .unwrap();
    for cut in [big.len() / 2, 40, 20, 9] {
        let e = decode(ImgKind::Png, &big[..cut]).unwrap_err();
        assert!(
            matches!(e, ImgError::Truncated | ImgError::Corrupt(_)),
            "corte {cut}: {e:?}"
        );
        assert!(
            e.to_string()
                .starts_with("No se puede mostrar esta imagen: "),
            "{e}"
        );
    }
    let e = decode(ImgKind::Png, &big[..big.len() / 2]).unwrap_err();
    assert_eq!(e, ImgError::Truncated, "{e}");

    let txt = b"fn main() { println!(\"no soy un png\"); }\n";
    let e = decode(ImgKind::Png, txt).unwrap_err();
    assert_eq!(
        e,
        ImgError::NotImage {
            expected: ImgKind::Png
        }
    );
    assert_eq!(
        e.to_string(),
        "No se puede mostrar esta imagen: el contenido no es PNG"
    );
    assert_eq!(header(ImgKind::Png, txt, txt.len() as u64), Err(e));

    assert_eq!(decode(ImgKind::Png, b""), Err(ImgError::Empty));
    assert_eq!(header(ImgKind::Png, b"", 0), Err(ImgError::Empty));
    assert_eq!(
        ImgError::Empty.to_string(),
        "No se puede mostrar esta imagen: el archivo está vacío"
    );
    // Basura con firma válida.
    let mut junk = fx("alpha.png");
    for b in junk.iter_mut().skip(33) {
        *b ^= 0x5A;
    }
    assert!(decode(ImgKind::Png, &junk).is_err());
}

#[test]
fn panico_capturado() {
    let r: Result<(), ImgError> = guarded(|| panic!("decodificador roto"));
    assert_eq!(r, Err(ImgError::Panic));
}

// ------------------------------------------------------------------ límites (S146, R38)

#[test]
fn check_limits_tamano_y_megapixeles() {
    assert_eq!(check_limits(MAX_FILE_BYTES, 10_000, 10_000), Ok(()));
    let e = check_limits(60 * 1024 * 1024, 10, 10).unwrap_err();
    assert_eq!(
        e,
        ImgError::TooLarge(LimitReason::FileBytes {
            total: 60 * 1024 * 1024,
            max: MAX_FILE_BYTES
        })
    );
    assert_eq!(
        e.to_string(),
        "No se puede mostrar esta imagen: es demasiado grande (60,0 MB; el máximo es 50,0 MB)"
    );
    let e = check_limits(1000, 10_001, 10_000).unwrap_err();
    assert_eq!(
        e,
        ImgError::TooLarge(LimitReason::Pixels {
            w: 10_001,
            h: 10_000,
            max: MAX_PIXELS
        })
    );
    assert!(
        e.to_string().contains("10001×10000 = 100,0 megapíxeles"),
        "{e}"
    );
    // Fase 1 con total grande: no hace falta leer más.
    let b = fx("alpha.png");
    assert!(matches!(
        header(ImgKind::Png, &b, 51 * 1024 * 1024),
        Err(ImgError::TooLarge(LimitReason::FileBytes { .. }))
    ));
    assert!(matches!(
        header(ImgKind::Svg, &fx("sample.svg"), SVG_MAX_BYTES + 1),
        Err(ImgError::TooLarge(_))
    ));
}

#[test]
fn cabecera_mentirosa_no_asigna() {
    // 100 000 × 100 000 declarados en ~60 bytes: la fase 1 y la decodificación lo rechazan sin asignar 40 GB.
    for (w, h) in [
        (100_000u32, 100_000u32),
        (20_000, 20_000),
        (u32::MAX / 2, 3),
    ] {
        let b = lying_png(w, h, 8);
        let hd = header(ImgKind::Png, &b, b.len() as u64);
        assert!(matches!(hd, Err(ImgError::TooLarge(_))), "{w}×{h}: {hd:?}");
        let t = Instant::now();
        let d = decode(ImgKind::Png, &b);
        assert!(
            matches!(d, Err(ImgError::TooLarge(_))),
            "{w}×{h}: {:?}",
            d.as_ref().err()
        );
        assert!(t.elapsed() < Duration::from_secs(1));
    }
    // 16 bits por canal: 90 MP × 8 B = 720 MB > MAX_ALLOC ⇒ rechazo por memoria, antes de asignar.
    let b = lying_png(10_000, 9_000, 16);
    assert_eq!(
        decode(ImgKind::Png, &b).unwrap_err(),
        ImgError::TooLarge(LimitReason::Alloc)
    );
    // GIF que declara 65535×65535 (4,3 GP).
    let mut gif = b"GIF89a".to_vec();
    gif.extend_from_slice(&[0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 0]);
    // Descriptor de imagen a pantalla completa, sin datos útiles.
    gif.extend_from_slice(&[
        0x2C, 0, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0, 2, 2, 0x44, 0x01, 0, 0x3B,
    ]);
    let hd = header(ImgKind::Gif, &gif, gif.len() as u64);
    assert!(matches!(hd, Err(ImgError::TooLarge(_))), "{hd:?}");
    let t = Instant::now();
    assert!(decode(ImgKind::Gif, &gif).is_err());
    assert!(t.elapsed() < Duration::from_secs(1));
}

#[test]
fn fase1_con_cabecera_fuera_de_los_64k_queda_pendiente() {
    // Solo los primeros bytes de un archivo más largo: dimensiones desconocidas, no error.
    let b = fx("multi.ico");
    let h = header(ImgKind::Ico, &b[..20], 10_000).unwrap();
    assert_eq!((h.kind, h.dims), (ImgKind::Ico, None));
    // Si el «head» es el archivo entero, el error es real.
    assert!(header(ImgKind::Ico, &b[..20], 20).is_err());
}

// ------------------------------------------------------------------ reducción (S160)

#[test]
fn fit_size_conserva_proporcion() {
    let c = TexCaps::default();
    assert_eq!(fit_size(8192, 3906, c), None);
    assert_eq!(fit_size(8200, 10, c), Some((8192, 9)));
    assert_eq!(fit_size(16_384, 1_024, c), Some((8192, 512)));
    assert_eq!(fit_size(16_384, 8_192, c), Some((8000, 4000)));
    let (w, h) = fit_size(6000, 6000, c).unwrap();
    assert!(
        w == h && (w as u64) * (h as u64) <= TEX_MAX_PIXELS && w >= 5650,
        "{w}×{h}"
    );
    let (w, h) = fit_size(10_000, 10_000, c).unwrap();
    assert!((w as u64) * (h as u64) <= TEX_MAX_PIXELS && w <= 8192 && w == h);
    assert_eq!(fit_size(100_000, 1000, c), Some((8192, 81)));
    assert_eq!(
        fit_size(
            100,
            50,
            TexCaps {
                max_side: 40,
                max_pixels: u64::MAX
            }
        ),
        Some((40, 20))
    );
    assert_eq!(
        fit_size(
            100,
            100,
            TexCaps {
                max_side: 1000,
                max_pixels: 2500
            }
        ),
        Some((50, 50))
    );
}

#[test]
fn reduccion_avisada_mostrada_a() {
    // Lado > 8192 real (8200×10).
    let b = png_of(8200, 10, [10, 20, 30, 255]);
    let d = decode(ImgKind::Png, &b).unwrap();
    assert_eq!(
        (d.orig_w, d.orig_h, d.width(), d.height(), d.downscaled),
        (8200, 10, 8192, 9, true)
    );
    assert_eq!(d.shown_note().as_deref(), Some("mostrada a 8192×9"));
    assert_eq!(px(&d, 100, 4), [30, 20, 10, 255]);
    // Megapíxeles (topes de prueba).
    let b = png_of(120, 80, [0, 0, 255, 255]);
    let d = decode_with(
        ImgKind::Png,
        &b,
        TexCaps {
            max_side: 8192,
            max_pixels: 2400,
        },
    )
    .unwrap();
    assert_eq!((d.width(), d.height(), d.downscaled), (60, 40, true));
    assert_eq!(d.shown_note().as_deref(), Some("mostrada a 60×40"));
    assert_eq!(px(&d, 30, 20), BLUE);
}

// ------------------------------------------------------------------ SVG hostil (R40, AC7)

#[test]
fn svg_script_no_se_ejecuta() {
    let d = svg(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10" onload="alert(1)">
        <script>throw new Error("x"); window.location='http://127.0.0.1/'</script>
        <rect width="10" height="10" fill="#00ff00"/></svg>"##,
    )
    .unwrap();
    assert_eq!(px(&d, 5, 5), GREEN);
}

#[test]
fn svg_sin_archivos_ni_urls_ni_svg_anidado() {
    // Un servidor local que registra cualquier conexión.
    let srv = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    srv.set_nonblocking(true).unwrap();
    let port = srv.local_addr().unwrap().port();
    // Un PNG real en disco: si se leyera, pintaría píxeles opacos.
    let dir = tempfile::tempdir().unwrap();
    let local = dir.path().join("secreto.png");
    std::fs::File::create(&local)
        .unwrap()
        .write_all(&png_of(4, 4, [255, 0, 0, 255]))
        .unwrap();
    let local = local.display().to_string();
    let nested =
        b64(br#"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"><rect width="4" height="4"/></svg>"#);
    let hrefs = [
        format!("file://{local}"),
        local.clone(),
        "secreto.png".to_string(),
        format!("http://127.0.0.1:{port}/a.png"),
        format!("https://127.0.0.1:{port}/a.png"),
        format!("data:image/svg+xml;base64,{nested}"),
        format!("data:text/plain;base64,{nested}"),
        "file:///etc/passwd".to_string(),
    ];
    for href in &hrefs {
        for tag in ["image", "feImage"] {
            let body = if tag == "image" {
                format!(r#"<image href="{href}" xlink:href="{href}" width="20" height="20"/>"#)
            } else {
                format!(
                    r#"<filter id="f"><feImage href="{href}" xlink:href="{href}"/></filter><rect width="20" height="20" filter="url(#f)" fill-opacity="0"/>"#
                )
            };
            let src = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="20" height="20">{body}</svg>"#
            );
            // Con resources_dir hipotético en el directorio del PNG tampoco: no se pasa ninguno.
            let d = svg(&src).unwrap_or_else(|e| panic!("{href} ({tag}): {e}"));
            assert!(
                all_transparent(&d),
                "{href} ({tag}) pintó algo: recurso externo cargado"
            );
        }
    }
    // <use> a un archivo externo y CSS @import tampoco.
    let src = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="20" height="20">
        <style>@import url("http://127.0.0.1:{port}/x.css");</style>
        <use xlink:href="file://{local}#a"/><use href="http://127.0.0.1:{port}/b.svg#b"/></svg>"#
    );
    assert!(all_transparent(&svg(&src).unwrap()));
    assert!(
        srv.accept().is_err(),
        "nadie debe haber conectado al servidor local"
    );
    // Entidad externa del DTD: no se resuelve.
    let src = format!(
        r#"<?xml version="1.0"?><!DOCTYPE svg [<!ENTITY x SYSTEM "file://{local}">]>
        <svg xmlns="http://www.w3.org/2000/svg" width="20" height="20"><text>&x;</text></svg>"#
    );
    assert!(svg(&src).is_err() || all_transparent(&svg(&src).unwrap()));
}

#[test]
fn svg_data_raster_si_se_pinta() {
    let png = b64(&png_of(4, 4, [0, 0, 255, 255]));
    let src = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20"><image href="data:image/png;base64,{png}" width="20" height="20"/></svg>"#
    );
    let d = svg(&src).unwrap();
    assert_eq!(px(&d, 10, 10), BLUE);
    // El mismo PNG con mime mentiroso (jpeg) se ignora.
    let src = src.replace("image/png", "image/jpeg");
    assert!(all_transparent(&svg(&src).unwrap()));
    // Un data:png que declara 100 000 × 100 000 se ignora (no lo decodifica tiny-skia).
    let lie = b64(&lying_png(100_000, 100_000, 8));
    let src = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20"><image href="data:image/png;base64,{lie}" width="20" height="20"/></svg>"#
    );
    assert!(all_transparent(&svg(&src).unwrap()));
}

#[test]
fn svg_topes_de_tamano() {
    // Tamaño intrínseco enorme ⇒ lado ≤ 4096 con proporción y nota.
    let d = svg(r#"<svg xmlns="http://www.w3.org/2000/svg" width="1000000" height="500000"><rect width="10" height="10"/></svg>"#)
        .unwrap();
    assert_eq!(
        (d.width(), d.height(), d.orig_w, d.downscaled),
        (4096, 2048, 1_000_000, true)
    );
    assert_eq!(d.shown_note().as_deref(), Some("mostrada a 4096×2048"));
    // Escala del monitor que excedería el tope.
    let d = decode_svg_with(
        br#"<svg xmlns="http://www.w3.org/2000/svg" width="3000" height="10"/>"#,
        2.0,
        no_fonts(),
    )
    .unwrap();
    assert_eq!((d.width(), d.height()), (4096, 14));
    // Archivo > 10 MB.
    let mut big = b"<svg xmlns=\"http://www.w3.org/2000/svg\">".to_vec();
    big.resize(SVG_MAX_BYTES as usize + 1, b' ');
    assert!(matches!(
        decode_svg_with(&big, 1.0, no_fonts()),
        Err(ImgError::TooLarge(_))
    ));
    // SVGZ: no se descomprime.
    assert!(matches!(
        resolve_kind(ImgKind::Svg, &[0x1F, 0x8B, 8, 0]),
        Err(ImgError::Unsupported { .. })
    ));
    // No SVG, no UTF-8, XML roto.
    assert_eq!(
        decode_svg_with(b"hola", 1.0, no_fonts()).unwrap_err(),
        ImgError::NotImage {
            expected: ImgKind::Svg
        }
    );
    assert!(matches!(
        decode_svg_with(b"<svg \xFF\xFE", 1.0, no_fonts()),
        Err(ImgError::SvgInvalid(_))
    ));
    let e = decode_svg_with(
        b"<svg xmlns='http://www.w3.org/2000/svg'><g>",
        1.0,
        no_fonts(),
    )
    .unwrap_err();
    assert!(
        matches!(e, ImgError::SvgInvalid(_)) && e.to_string().contains("SVG no válido"),
        "{e}"
    );
}

#[test]
fn svg_hostil_profundidad_entidades_y_filtros_acotados() {
    // Anidamiento profundo de <g> y de <use>: error o imagen, sin desbordar la pila ni colgarse.
    let t = Instant::now();
    let deep = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10">{}<rect width="10" height="10"/>{}</svg>"#,
        "<g>".repeat(5000),
        "</g>".repeat(5000)
    );
    let _ = svg(&deep);
    let mut uses = String::from(r#"<rect id="u0" width="1" height="1"/>"#);
    for i in 1..60 {
        uses.push_str(&format!(
            r##"<g id="u{i}"><use href="#u{}"/><use href="#u{}" x="1"/></g>"##,
            i - 1,
            i - 1
        ));
    }
    let _ = svg(&format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10">{uses}</svg>"#
    ));
    // «Billion laughs».
    let mut ents = String::from(r#"<!ENTITY l0 "jajajajajajajajajaja">"#);
    for i in 1..10 {
        ents.push_str(&format!(
            r#"<!ENTITY l{i} "{}">"#,
            format!("&l{};", i - 1).repeat(10)
        ));
    }
    let bomb = format!(
        r#"<?xml version="1.0"?><!DOCTYPE svg [{ents}]><svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><text>&l9;</text></svg>"#
    );
    assert!(
        matches!(svg(&bomb), Err(ImgError::SvgInvalid(_))),
        "la bomba de entidades se corta"
    );
    assert!(
        t.elapsed() < Duration::from_secs(20),
        "profundidad/entidades: {:?}",
        t.elapsed()
    );

    // Filtros caros: se estiman y se rechazan antes de rasterizar (resvg no se puede abortar). Calibrado en release:
    // feMorphology radio 50 sobre 1024² con región 200 % ≈ 43 s; feTurbulence 8 octavas ≈ 1,5 s; feGaussianBlur ≈ 0,5 s.
    let filt = |prims: &str, region: &str, n: usize, side: u32| {
        let mut body = format!(r#"<filter id="f" {region}>{prims}</filter>"#);
        for _ in 0..n {
            body.push_str(&format!(
                r#"<rect width="{side}" height="{side}" filter="url(#f)"/>"#
            ));
        }
        svg(&format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{side}" height="{side}">{body}</svg>"#
        ))
    };
    let big = r#"x="-50%" y="-50%" width="200%" height="200%""#;
    let conv = format!(
        r#"<feConvolveMatrix order="40" kernelMatrix="{}"/>"#,
        "1 ".repeat(1600)
    );
    for (prims, region, n) in [
        (r#"<feMorphology radius="50"/>"#, big, 1),
        (r#"<feMorphology radius="500"/>"#, "", 1),
        (
            r#"<feTurbulence baseFrequency="0.05" numOctaves="8"/><feGaussianBlur stdDeviation="300"/>"#,
            big,
            4,
        ),
        (conv.as_str(), "", 1),
        (
            r#"<feFlood/>"#,
            r#"filterUnits="userSpaceOnUse" x="-1000000" y="-1000000" width="2000000" height="2000000""#,
            1,
        ),
    ] {
        let t = Instant::now();
        let r = filt(prims, region, n, 1024);
        assert_eq!(
            r.as_ref().err(),
            Some(&ImgError::SvgTooComplex),
            "{prims} {region}"
        );
        assert!(
            t.elapsed() < Duration::from_secs(5),
            "{prims}: {:?}",
            t.elapsed()
        );
    }
    assert!(ImgError::SvgTooComplex
        .to_string()
        .contains("demasiado costoso"));
    // Un filtro normal (sombra/desenfoque pequeño) sí se dibuja.
    let d = filt(r#"<feGaussianBlur stdDeviation="2"/>"#, "", 1, 64).unwrap();
    assert!(d.bgra.pixels().any(|p| p.0[3] > 0));
}

/// QA 73: SVG legítimos típicos no deben rechazarse por el presupuesto de filtros (R40).
#[test]
fn svg_legitimos_con_filtros_no_se_rechazan() {
    let ns = r#"xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink""#;
    let cases: Vec<(&str, String)> = vec![
        (
            "icono 24px con feGaussianBlur pequeño",
            format!(
                r##"<svg {ns} width="24" height="24" viewBox="0 0 24 24"><defs><filter id="b"><feGaussianBlur stdDeviation="0.5"/></filter></defs><circle cx="12" cy="12" r="8" fill="#36c" filter="url(#b)"/></svg>"##
            ),
        ),
        (
            "icono 512px con blur y mezcla",
            format!(
                r##"<svg {ns} width="512" height="512"><defs><filter id="b"><feGaussianBlur in="SourceAlpha" stdDeviation="4"/><feOffset dx="2" dy="2"/><feMerge><feMergeNode/><feMergeNode in="SourceGraphic"/></feMerge></filter></defs><g filter="url(#b)"><rect x="64" y="64" width="384" height="384" rx="40" fill="#c33"/><path d="M128 256h256" stroke="#fff" stroke-width="24"/></g></svg>"##
            ),
        ),
        (
            "logo 1024px con degradados y texto",
            format!(
                r##"<svg {ns} width="1024" height="512"><defs><linearGradient id="g"><stop offset="0" stop-color="#f90"/><stop offset="1" stop-color="#c06"/></linearGradient></defs><rect width="1024" height="512" fill="url(#g)"/><circle cx="256" cy="256" r="160" fill="#fff" opacity=".8"/><text x="480" y="290" font-size="120">Logo</text></svg>"##
            ),
        ),
        (
            "sombra feDropShadow 800x600",
            format!(
                r##"<svg {ns} width="800" height="600"><defs><filter id="s" x="-20%" y="-20%" width="140%" height="140%"><feDropShadow dx="6" dy="6" stdDeviation="8" flood-opacity=".5"/></filter></defs><rect x="100" y="100" width="600" height="400" rx="24" fill="#fff" stroke="#999" filter="url(#s)"/></svg>"##
            ),
        ),
        (
            "2000x2000 con desenfoque moderado sobre todo el lienzo",
            format!(
                r##"<svg {ns} width="2000" height="2000"><defs><filter id="b" x="-10%" y="-10%" width="120%" height="120%"><feGaussianBlur stdDeviation="20"/></filter></defs><rect width="2000" height="2000" fill="#369"/><circle cx="1000" cy="1000" r="700" fill="#fc0" filter="url(#b)"/></svg>"##
            ),
        ),
        (
            "2000x2000 con sombra de grupo grande (blur+offset+flood+composite+merge)",
            format!(
                r##"<svg {ns} width="2000" height="2000"><defs><filter id="s" x="-25%" y="-25%" width="150%" height="150%"><feGaussianBlur in="SourceAlpha" stdDeviation="30"/><feOffset dx="20" dy="20" result="o"/><feFlood flood-color="#000" flood-opacity=".4"/><feComposite in2="o" operator="in"/><feMerge><feMergeNode/><feMergeNode in="SourceGraphic"/></feMerge></filter></defs><g filter="url(#s)"><rect x="200" y="200" width="1600" height="1600" fill="#eee"/></g></svg>"##
            ),
        ),
        ("iconos repetidos (40 usos de blur en 1024px)", {
            let mut b = String::new();
            for i in 0..40 {
                b.push_str(&format!(
                    r##"<circle cx="{}" cy="{}" r="20" fill="#36c" filter="url(#b)"/>"##,
                    40 + (i % 8) * 120,
                    40 + (i / 8) * 120
                ));
            }
            format!(
                r##"<svg {ns} width="1024" height="1024"><defs><filter id="b"><feGaussianBlur stdDeviation="3"/></filter></defs>{b}</svg>"##
            )
        }),
    ];
    for (name, src) in cases {
        let t = Instant::now();
        let r = svg(&src);
        eprintln!(
            "QA73 {name}: {:?} en {:?}",
            r.as_ref().map(|d| (d.width(), d.height())),
            t.elapsed()
        );
        assert!(r.is_ok(), "{name}: {:?}", r.err());
    }
}

#[test]
fn mensajes_legibles() {
    assert_eq!(human_bytes(512), "512 B");
    assert_eq!(human_bytes(1536), "1,5 KB");
    assert_eq!(human_bytes(1_258_291), "1,2 MB");
    assert_eq!(
        ImgError::Truncated.to_string(),
        "No se puede mostrar esta imagen: el archivo está truncado (incompleto)"
    );
    assert!(ImgError::TooLarge(LimitReason::Alloc)
        .to_string()
        .contains("demasiada memoria"));
}
