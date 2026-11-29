//! Imagen del portapapeles de Windows -> PNG (story 59, FR-41, architecture §10.5, R25). Puro y sin E/S: los bytes los
//! entrega `agm-ui::winclip` (`"PNG"` registrado, `CF_DIBV5` o `CF_DIB`) y la conversión corre en un hilo de fondo.
//! El parser admite `BITMAPINFOHEADER`/V4/V5, 24 y 32 bpp, `BI_RGB`/`BI_BITFIELDS`/`BI_ALPHABITFIELDS`, alto negativo
//! (de arriba abajo) y rechaza con un motivo lo demás (paletas, RLE, JPEG/PNG incrustado, cabecera CORE).
use crate::clock;

/// Tope de píxeles (64 MP) y de bytes RGBA (256 MB).
pub const MAX_PIXELS: u64 = 64_000_000;
/// Tope del bloque crudo que se copia del portapapeles (64 MP * 4 B + cabecera/máscaras).
pub const MAX_RAW_BYTES: usize = 256 * 1024 * 1024 + 4096;

/// Formato del bloque crudo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RawKind {
    /// Bytes de un PNG completo (formato registrado «PNG»): se usan tal cual.
    Png,
    /// `CF_DIB` o `CF_DIBV5`: cabecera + píxeles (sin `BITMAPFILEHEADER`).
    Dib,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawImage {
    pub kind: RawKind,
    pub bytes: Vec<u8>,
}

const PNG_SIG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

fn u16le(b: &[u8], o: usize) -> u32 {
    u16::from_le_bytes([b[o], b[o + 1]]) as u32
}
fn u32le(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

/// Imagen RGBA8 (fila 0 = arriba).
#[derive(Debug, PartialEq, Eq)]
pub struct Rgba {
    pub w: u32,
    pub h: u32,
    pub data: Vec<u8>,
}

/// Convierte el bloque crudo en los bytes de un PNG.
pub fn to_png(raw: &RawImage) -> Result<Vec<u8>, String> {
    match raw.kind {
        RawKind::Png => {
            if raw.bytes.len() < 33 || raw.bytes[..8] != PNG_SIG {
                return Err("La imagen del portapapeles no es un PNG válido".into());
            }
            Ok(raw.bytes.clone())
        }
        RawKind::Dib => encode_png(&dib_to_rgba(&raw.bytes)?),
    }
}

/// Extrae un canal con máscara arbitraria a 0..=255.
fn chan(px: u32, mask: u32) -> u8 {
    if mask == 0 {
        return 0;
    }
    let shift = mask.trailing_zeros();
    let max = mask >> shift;
    let v = (px & mask) >> shift;
    if max == 255 {
        v as u8
    } else {
        ((v as u64 * 255 + max as u64 / 2) / max as u64) as u8
    }
}

/// Máscara contigua (una con huecos es basura).
fn mask_ok(m: u32) -> bool {
    m == 0 || {
        let s = m >> m.trailing_zeros();
        s & s.wrapping_add(1) == 0
    }
}

pub fn dib_to_rgba(d: &[u8]) -> Result<Rgba, String> {
    let bad = |m: &str| Err(format!("Formato de imagen no soportado: {m}"));
    let trunc = || "La imagen del portapapeles está truncada".to_string();
    if d.len() < 40 {
        return Err(trunc());
    }
    let hsize = u32le(d, 0) as usize;
    if hsize == 12 {
        return bad("cabecera antigua (OS/2)");
    }
    if !matches!(hsize, 40 | 52 | 56 | 108 | 124) || d.len() < hsize {
        return bad("cabecera de mapa de bits desconocida");
    }
    let w = u32le(d, 4) as i32;
    let hraw = u32le(d, 8) as i32;
    let bpp = u16le(d, 14);
    let comp = u32le(d, 16);
    let clr_used = u32le(d, 32) as usize;
    if w <= 0 || hraw == 0 || hraw == i32::MIN {
        return bad("dimensiones no válidas");
    }
    let (w, h, top_down) = (w as u32, hraw.unsigned_abs(), hraw < 0);
    if u64::from(w) * u64::from(h) > MAX_PIXELS {
        return Err(format!(
            "La imagen es demasiado grande ({w}×{h}; máximo 64 megapíxeles)"
        ));
    }
    if u16le(d, 12) != 1 {
        return bad("planos distintos de 1");
    }
    if bpp != 24 && bpp != 32 {
        return bad(&format!("{bpp} bits por píxel (solo 24 y 32; sin paleta)"));
    }
    // Máscaras (R, G, B, A) y desplazamiento de los píxeles.
    let mut off = hsize;
    let masks = match comp {
        0 if bpp == 32 => [0x00FF_0000, 0x0000_FF00, 0x0000_00FF, 0xFF00_0000],
        0 => [0; 4],
        3 | 6 if bpp == 32 => {
            // V2+ (52 B o más) llevan las máscaras DENTRO de la cabecera (R,G,B y, desde 56 B, A); la de 40 B las
            // trae justo detrás (3, o 4 con BI_ALPHABITFIELDS).
            let count = if hsize >= 56 {
                4
            } else if hsize == 52 {
                3
            } else if comp == 6 {
                4
            } else {
                3
            };
            if hsize == 40 {
                off += 4 * count;
            }
            if d.len() < 40 + 4 * count {
                return Err(trunc());
            }
            let mut m = [0u32; 4];
            for (k, slot) in m.iter_mut().enumerate().take(count) {
                *slot = u32le(d, 40 + 4 * k);
            }
            if m[0] | m[1] | m[2] == 0 {
                return bad("máscaras de color vacías");
            }
            m
        }
        3 | 6 => return bad("BI_BITFIELDS con 24 bits"),
        _ => return bad(&format!("compresión {comp} (RLE/JPEG/PNG incrustado)")),
    };
    if !masks.iter().all(|&m| mask_ok(m))
        || masks[0] & masks[1] != 0
        || masks[0] & masks[2] != 0
        || masks[1] & masks[2] != 0
    {
        return bad("máscaras de color incoherentes");
    }
    off = off.saturating_add(clr_used.min(1 << 20).saturating_mul(4));
    let stride = (w as usize * bpp as usize).div_ceil(32) * 4;
    let need = stride
        .checked_mul(h as usize)
        .and_then(|n| n.checked_add(off))
        .ok_or("dimensiones no válidas")?;
    if d.len() < need {
        return Err(trunc());
    }
    let bytes_px = (bpp / 8) as usize;
    let mut out = vec![0u8; w as usize * h as usize * 4];
    let mut any_alpha = false;
    for y in 0..h as usize {
        let src_y = if top_down { y } else { h as usize - 1 - y };
        let row = &d[off + src_y * stride..off + src_y * stride + w as usize * bytes_px];
        let dst = &mut out[y * w as usize * 4..(y + 1) * w as usize * 4];
        for (x, px) in row.chunks_exact(bytes_px).enumerate() {
            let o = &mut dst[x * 4..x * 4 + 4];
            if bpp == 24 {
                (o[0], o[1], o[2], o[3]) = (px[2], px[1], px[0], 255);
            } else {
                let v = u32le(px, 0);
                o[0] = chan(v, masks[0]);
                o[1] = chan(v, masks[1]);
                o[2] = chan(v, masks[2]);
                o[3] = chan(v, masks[3]);
                any_alpha |= o[3] != 0;
            }
        }
    }
    // Alfa solo si algún píxel lo usa: un DIB de 32 bpp sin alfa lo deja en 0 y saldría invisible.
    if bpp == 32 && !any_alpha {
        out.as_chunks_mut::<4>()
            .0
            .iter_mut()
            .for_each(|p| p[3] = 255);
    }
    Ok(Rgba { w, h, data: out })
}

/// Codifica en PNG (RGB si todo es opaco, RGBA si no; compresión rápida).
pub fn encode_png(img: &Rgba) -> Result<Vec<u8>, String> {
    let opaque = img.data.as_chunks::<4>().0.iter().all(|p| p[3] == 255);
    let mut out = Vec::with_capacity(img.data.len() / 3);
    {
        let mut enc = png::Encoder::new(&mut out, img.w, img.h);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_compression(png::Compression::Fast);
        let rgb;
        let data: &[u8] = if opaque {
            enc.set_color(png::ColorType::Rgb);
            let mut v = Vec::with_capacity(img.data.len() / 4 * 3);
            img.data
                .as_chunks::<4>()
                .0
                .iter()
                .for_each(|p| v.extend_from_slice(&p[..3]));
            rgb = v;
            &rgb
        } else {
            enc.set_color(png::ColorType::Rgba);
            &img.data
        };
        let mut w = enc
            .write_header()
            .map_err(|e| format!("No se pudo codificar el PNG: {e}"))?;
        w.write_image_data(data)
            .map_err(|e| format!("No se pudo codificar el PNG: {e}"))?;
    }
    Ok(out)
}

/// Dimensiones de un PNG (de su IHDR), para comprobaciones.
pub fn png_size(b: &[u8]) -> Option<(u32, u32)> {
    (b.len() >= 24 && b[..8] == PNG_SIG && &b[12..16] == b"IHDR").then(|| {
        (
            u32::from_be_bytes([b[16], b[17], b[18], b[19]]),
            u32::from_be_bytes([b[20], b[21], b[22], b[23]]),
        )
    })
}

/// (año, mes, día) civil de un día desde la época Unix (algoritmo de Howard Hinnant).
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// `captura-YYYY-MM-DD-HHMMSS.png` con la hora local de `ms` (época Unix en ms) y el desfase `offset_min`.
pub fn capture_name_at(ms: u64, offset_min: i64) -> String {
    let local = (ms / 1000) as i64 + offset_min * 60;
    let (y, mo, d) = civil(local.div_euclid(86_400));
    let s = local.rem_euclid(86_400);
    format!(
        "captura-{y:04}-{mo:02}-{d:02}-{:02}{:02}{:02}.png",
        s / 3600,
        s % 3600 / 60,
        s % 60
    )
}

/// Nombre de captura con el reloj local actual.
pub fn capture_name() -> String {
    let ms = clock::now_ms();
    capture_name_at(ms, clock::local_offset_min(ms))
}

/// Candidato `n` (0 = el nombre tal cual; 1 = `… copia.png`; 2 = `… copia 2.png`…), sin sobrescribir nunca (S72).
pub fn candidate(name: &str, n: u32) -> String {
    if n == 0 {
        return name.to_string();
    }
    let (stem, ext) = name.rsplit_once('.').unwrap_or((name, ""));
    let tag = if n == 1 {
        " copia".to_string()
    } else {
        format!(" copia {n}")
    };
    if ext.is_empty() {
        format!("{stem}{tag}")
    } else {
        format!("{stem}{tag}.{ext}")
    }
}

/// Resultado de un intento de crear un archivo nuevo.
#[derive(Debug, PartialEq, Eq)]
pub enum Create {
    /// Ya existía (no se tocó): se prueba el siguiente candidato.
    Exists,
    Fail(String),
}

/// Crea con `create` el primer nombre libre de `base`, `base copia`, `base copia 2`… (hasta 1000). Devuelve el elegido.
pub fn save_unique(
    base: &str,
    mut create: impl FnMut(&str) -> Result<(), Create>,
) -> Result<String, String> {
    for n in 0..1000 {
        let name = candidate(base, n);
        match create(&name) {
            Ok(()) => return Ok(name),
            Err(Create::Exists) => continue,
            Err(Create::Fail(m)) => return Err(m),
        }
    }
    Err("Demasiadas capturas con el mismo nombre en la carpeta".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// DIB sintético; `rows[fila][col]` = [r,g,b,a] en el orden de ALMACENAMIENTO. `masks` van dentro de la cabecera
    /// (V2+) o, con `masks_after`, justo detrás de una cabecera de 40 B.
    fn dib(
        hsize: usize,
        comp: u32,
        bpp: u16,
        h: i32,
        rows: &[Vec<[u8; 4]>],
        masks: Option<[u32; 4]>,
        masks_after: bool,
    ) -> Vec<u8> {
        let w = rows[0].len() as i32;
        let mut d = vec![0u8; hsize];
        d[..4].copy_from_slice(&(hsize as u32).to_le_bytes());
        d[4..8].copy_from_slice(&w.to_le_bytes());
        d[8..12].copy_from_slice(&h.to_le_bytes());
        d[12..14].copy_from_slice(&1u16.to_le_bytes());
        d[14..16].copy_from_slice(&bpp.to_le_bytes());
        d[16..20].copy_from_slice(&comp.to_le_bytes());
        if let Some(m) = masks {
            if masks_after {
                for v in &m[..3] {
                    d.extend_from_slice(&v.to_le_bytes());
                }
            } else {
                for (k, v) in m.iter().enumerate() {
                    d[40 + 4 * k..44 + 4 * k].copy_from_slice(&v.to_le_bytes());
                }
            }
        }
        for row in rows {
            let mut r = Vec::new();
            for p in row {
                if bpp == 24 {
                    r.extend_from_slice(&[p[2], p[1], p[0]]);
                } else {
                    r.extend_from_slice(&[p[2], p[1], p[0], p[3]]);
                }
            }
            while r.len() % 4 != 0 {
                r.push(0);
            }
            d.extend_from_slice(&r);
        }
        d
    }

    const A: [u8; 4] = [255, 0, 0, 255];
    const B: [u8; 4] = [0, 255, 0, 255];
    const C: [u8; 4] = [0, 0, 255, 255];
    const D: [u8; 4] = [10, 20, 30, 255];

    #[test]
    fn bgr24_de_abajo_arriba_con_relleno_de_fila() {
        // 3 px de ancho => stride 12 (9 + 3 de relleno). Se almacena primero la fila de ABAJO.
        let d = dib(40, 0, 24, 2, &[vec![C, D, A], vec![A, B, C]], None, false);
        let img = dib_to_rgba(&d).unwrap();
        assert_eq!((img.w, img.h), (3, 2));
        assert_eq!(
            &img.data[..12],
            &[255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255],
            "fila superior = la última almacenada"
        );
        assert_eq!(&img.data[12..16], &[0, 0, 255, 255]);
    }

    #[test]
    fn top_down_con_alto_negativo() {
        let d = dib(40, 0, 24, -2, &[vec![A, B], vec![C, D]], None, false);
        let img = dib_to_rgba(&d).unwrap();
        assert_eq!(&img.data[..4], &A);
        assert_eq!(&img.data[8..12], &C);
    }

    #[test]
    fn bgrx32_sin_alfa_sale_opaco() {
        let z = |p: [u8; 4]| [p[0], p[1], p[2], 0];
        let d = dib(40, 0, 32, 1, &[vec![z(A), z(B)]], None, false);
        assert_eq!(
            dib_to_rgba(&d).unwrap().data,
            vec![255, 0, 0, 255, 0, 255, 0, 255]
        );
    }

    #[test]
    fn bgra32_con_alfa_se_conserva() {
        let d = dib(
            40,
            0,
            32,
            1,
            &[vec![[255, 0, 0, 128], [0, 255, 0, 0]]],
            None,
            false,
        );
        let img = dib_to_rgba(&d).unwrap();
        assert_eq!(img.data, vec![255, 0, 0, 128, 0, 255, 0, 0]);
        assert_eq!(png_size(&encode_png(&img).unwrap()), Some((2, 1)));
    }

    #[test]
    fn v5_con_mascaras_bitfields() {
        let m = [0x00FF_0000, 0x0000_FF00, 0x0000_00FF, 0xFF00_0000];
        let d = dib(124, 3, 32, 1, &[vec![[1, 2, 3, 200]]], Some(m), false);
        assert_eq!(dib_to_rgba(&d).unwrap().data, vec![1, 2, 3, 200]);
        // Máscaras RGBA (R en el byte bajo): los bytes B,G,R,A = 3,2,1,200 dan R=3 (byte 0), G=2, B=1.
        let m = [0x0000_00FF, 0x0000_FF00, 0x00FF_0000, 0xFF00_0000];
        let d = dib(124, 3, 32, 1, &[vec![[1, 2, 3, 200]]], Some(m), false);
        assert_eq!(dib_to_rgba(&d).unwrap().data, vec![3, 2, 1, 200]);
    }

    #[test]
    fn info_header_con_bitfields_y_mascaras_tras_la_cabecera() {
        let m = [0x00FF_0000, 0x0000_FF00, 0x0000_00FF, 0];
        let d = dib(40, 3, 32, 1, &[vec![[9, 8, 7, 0]]], Some(m), true);
        assert_eq!(dib_to_rgba(&d).unwrap().data, vec![9, 8, 7, 255]);
    }

    #[test]
    fn rechazos_con_motivo() {
        assert!(dib_to_rgba(&[0; 10]).unwrap_err().contains("truncada"));
        let ok = dib(40, 0, 24, 1, &[vec![A]], None, false);
        let mut d = ok.clone();
        d.truncate(d.len() - 2);
        assert!(dib_to_rgba(&d).unwrap_err().contains("truncada"));
        let mut p = ok.clone();
        p[14..16].copy_from_slice(&8u16.to_le_bytes());
        assert!(dib_to_rgba(&p).unwrap_err().contains("paleta"));
        let mut rle = ok.clone();
        rle[16..20].copy_from_slice(&1u32.to_le_bytes());
        assert!(dib_to_rgba(&rle).unwrap_err().contains("compresión"));
        let mut core = ok.clone();
        core[..4].copy_from_slice(&12u32.to_le_bytes());
        assert!(dib_to_rgba(&core).unwrap_err().contains("OS/2"));
        let mut big = ok;
        big[4..8].copy_from_slice(&100_000i32.to_le_bytes());
        big[8..12].copy_from_slice(&100_000i32.to_le_bytes());
        assert!(dib_to_rgba(&big).unwrap_err().contains("demasiado grande"));
    }

    #[test]
    fn png_valido_con_cabecera_y_dimensiones() {
        let d = dib(
            40,
            0,
            24,
            2,
            &[vec![A, B, C, D], vec![D, C, B, A]],
            None,
            false,
        );
        let png = to_png(&RawImage {
            kind: RawKind::Dib,
            bytes: d,
        })
        .unwrap();
        assert_eq!(png_size(&png), Some((4, 2)));
        let mut r = png::Decoder::new(std::io::Cursor::new(&png))
            .read_info()
            .unwrap();
        let mut buf = vec![0; r.output_buffer_size().unwrap()];
        let info = r.next_frame(&mut buf).unwrap();
        assert_eq!(
            (info.width, info.height, info.color_type),
            (4, 2, png::ColorType::Rgb)
        );
        assert_eq!(
            &buf[..3],
            &[10, 20, 30],
            "fila superior = la última almacenada (de abajo arriba)"
        );
    }

    #[test]
    fn png_registrado_se_usa_tal_cual_y_basura_se_rechaza() {
        let png = encode_png(&Rgba {
            w: 1,
            h: 1,
            data: vec![1, 2, 3, 255],
        })
        .unwrap();
        assert_eq!(
            to_png(&RawImage {
                kind: RawKind::Png,
                bytes: png.clone()
            })
            .unwrap(),
            png
        );
        assert!(to_png(&RawImage {
            kind: RawKind::Png,
            bytes: vec![1; 100]
        })
        .is_err());
    }

    #[test]
    fn guardado_sin_sobrescribir() {
        let mut taken = vec!["a.png".to_string(), "a copia.png".to_string()];
        let r = save_unique("a.png", |n| {
            if taken.iter().any(|t| t == n) {
                Err(Create::Exists)
            } else {
                taken.push(n.to_string());
                Ok(())
            }
        });
        assert_eq!(r.as_deref(), Ok("a copia 2.png"));
        assert_eq!(
            save_unique("a.png", |_| Err(Create::Fail("x".into()))),
            Err("x".into())
        );
        assert!(save_unique("a.png", |_| Err(Create::Exists)).is_err());
    }

    #[test]
    fn nombres() {
        // 2026-11-24 09:05:07 UTC
        let ms = 1_795_511_107_000;
        assert_eq!(capture_name_at(ms, 0), "captura-2026-11-24-090507.png");
        assert_eq!(capture_name_at(ms, -180), "captura-2026-11-24-060507.png");
        assert_eq!(
            capture_name_at(ms, 15 * 60),
            "captura-2026-11-25-000507.png",
            "cambio de día"
        );
        assert_eq!(
            capture_name_at(951_782_400_000, 0),
            "captura-2000-02-29-000000.png",
            "bisiesto"
        );
        assert_eq!(candidate("a.png", 0), "a.png");
        assert_eq!(candidate("a.png", 1), "a copia.png");
        assert_eq!(candidate("a.png", 3), "a copia 3.png");
    }
}
