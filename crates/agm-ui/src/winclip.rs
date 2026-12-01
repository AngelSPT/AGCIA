//! Portapapeles de archivos de Windows (story 48, FR-35, architecture §9.7, S69): `CF_HDROP` + «Preferred DropEffect»
//! en ambos sentidos. Implementa [`FileClipboard`] con el portapapeles del SISTEMA como fuente de verdad (cubre el
//! Explorador, VS Code y otras apps, y entre proyectos de AGCIA). Solo se conserva el número de secuencia
//! (`GetClipboardSequenceNumber`) para atenuar las filas «cortadas» mientras el portapapeles siga siendo el nuestro.
//!
//! El formato y la clasificación de rutas (puros, con tests en WSL y Windows) viven en `agm_core::treeops`; aquí solo
//! está la fontanería Win32. `OpenClipboard` se reintenta un número ACOTADO de veces (otro proceso puede tenerlo
//! abierto un instante) y se cierra siempre (guarda RAII): nunca se bloquea el hilo de UI más de unos milisegundos.
use agm_core::clipimg::{RawImage, RawKind, MAX_RAW_BYTES};
use agm_core::diag::LockOk;
use agm_core::treeops::{self, ClipItem, FileClip, FileClipboard, HDROP_MAX_BYTES};
use std::sync::Mutex;
use std::time::Duration;
use windows::core::w;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber,
    IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE,
};
use windows::Win32::System::Ole::{CF_DIB, CF_DIBV5, CF_HDROP, CF_UNICODETEXT};

/// Reintentos de `OpenClipboard` (5 ms entre cada uno): como mucho ~35 ms en el peor caso.
const OPEN_TRIES: u32 = 8;
const OPEN_WAIT: Duration = Duration::from_millis(5);

/// `DROPEFFECT_COPY` / `DROPEFFECT_MOVE`.
const EFFECT_COPY: u32 = 1;
const EFFECT_MOVE: u32 = 2;

/// Portapapeles abierto; se cierra al soltarlo.
struct Open;
impl Open {
    fn new() -> Option<Open> {
        for i in 0..OPEN_TRIES {
            if unsafe { OpenClipboard(None) }.is_ok() {
                return Some(Open);
            }
            if i + 1 < OPEN_TRIES {
                std::thread::sleep(OPEN_WAIT);
            }
        }
        None
    }
}
impl Drop for Open {
    fn drop(&mut self) {
        let _ = unsafe { CloseClipboard() };
    }
}

/// Formato registrado «PNG» (Recortes, navegadores, GIMP…): bytes de un PNG completo.
fn png_format() -> u32 {
    unsafe { RegisterClipboardFormatW(w!("PNG")) }
}

/// Formatos de imagen por prioridad (story 59, S104): «PNG» > `CF_DIBV5` > `CF_DIB`.
fn image_formats() -> [(u32, RawKind); 3] {
    [
        (png_format(), RawKind::Png),
        (CF_DIBV5.0 as u32, RawKind::Dib),
        (CF_DIB.0 as u32, RawKind::Dib),
    ]
}

fn effect_format() -> u32 {
    unsafe { RegisterClipboardFormatW(w!("Preferred DropEffect")) }
}

/// Copia `data` a un bloque global movible y lo entrega al portapapeles (que pasa a ser su dueño si sale bien).
fn put(format: u32, data: &[u8]) -> bool {
    unsafe {
        let Ok(h) = GlobalAlloc(GMEM_MOVEABLE, data.len()) else {
            return false;
        };
        let p = GlobalLock(h);
        if p.is_null() {
            let _ = GlobalFree(Some(h));
            return false;
        }
        std::ptr::copy_nonoverlapping(data.as_ptr(), p as *mut u8, data.len());
        let _ = GlobalUnlock(h);
        if SetClipboardData(format, Some(HANDLE(h.0))).is_err() {
            let _ = GlobalFree(Some(h));
            return false;
        }
        true
    }
}

/// Lee como mucho `max` bytes del bloque del formato; `Err(tamaño)` si es mayor (no se copia).
fn read(format: u32, max: usize) -> Result<Vec<u8>, usize> {
    unsafe {
        let Ok(h) = GetClipboardData(format) else {
            return Ok(Vec::new());
        };
        let hg = HGLOBAL(h.0);
        let size = GlobalSize(hg);
        if size > max {
            return Err(size);
        }
        let p = GlobalLock(hg);
        if p.is_null() {
            return Ok(Vec::new());
        }
        let v = std::slice::from_raw_parts(p as *const u8, size).to_vec();
        let _ = GlobalUnlock(hg);
        Ok(v)
    }
}

#[derive(Default)]
pub struct WinClipboard {
    /// Lo último que este proceso publicó (con su número de secuencia): solo para atenuar filas cortadas.
    ours: Mutex<Option<FileClip>>,
}

impl FileClipboard for WinClipboard {
    fn set(&self, items: Vec<ClipItem>, cut: bool) -> u64 {
        let paths: Vec<String> = items.iter().map(treeops::to_windows_path).collect();
        let data = treeops::hdrop_encode(&paths);
        {
            let Some(_open) = Open::new() else { return 0 };
            if unsafe { EmptyClipboard() }.is_err() || !put(CF_HDROP.0 as u32, &data) {
                return 0;
            }
            let effect = if cut { EFFECT_MOVE } else { EFFECT_COPY };
            let _ = put(effect_format(), &effect.to_le_bytes());
        }
        let seq = unsafe { GetClipboardSequenceNumber() } as u64;
        *self.ours.lock_ok() = Some(FileClip {
            items,
            cut,
            seq,
            rejected: vec![],
        });
        seq
    }

    fn get(&self) -> Option<FileClip> {
        if unsafe { IsClipboardFormatAvailable(CF_HDROP.0 as u32) }.is_err() {
            return None;
        }
        let (bytes, cut, seq) = {
            let _open = Open::new()?;
            let seq = unsafe { GetClipboardSequenceNumber() } as u64;
            let bytes = match read(CF_HDROP.0 as u32, HDROP_MAX_BYTES) {
                Ok(b) => b,
                Err(_) => {
                    return Some(FileClip {
                        items: vec![],
                        cut: false,
                        seq,
                        rejected: vec![
                            "La lista de archivos del portapapeles es demasiado grande".into()
                        ],
                    })
                }
            };
            let effect = effect_format();
            let cut = unsafe { IsClipboardFormatAvailable(effect) }.is_ok()
                && read(effect, 16)
                    .ok()
                    .filter(|b| b.len() >= 4)
                    .is_some_and(|b| {
                        u32::from_le_bytes([b[0], b[1], b[2], b[3]]) & EFFECT_MOVE != 0
                    });
            (bytes, cut, seq)
        };
        match treeops::hdrop_decode(&bytes) {
            Ok(paths) => Some(treeops::clip_from_paths(&paths, cut, seq)),
            Err(m) => Some(FileClip {
                items: vec![],
                cut: false,
                seq,
                rejected: vec![m],
            }),
        }
    }

    fn clear(&self) {
        if let Some(_open) = Open::new() {
            let _ = unsafe { EmptyClipboard() };
        }
        *self.ours.lock_ok() = None;
    }

    fn cut_pending(&self) -> Option<FileClip> {
        let g = self.ours.lock_ok();
        let c = g.as_ref().filter(|c| c.cut)?;
        (unsafe { GetClipboardSequenceNumber() } as u64 == c.seq).then(|| c.clone())
    }

    fn has_items(&self) -> bool {
        unsafe { IsClipboardFormatAvailable(CF_HDROP.0 as u32) }.is_ok()
    }

    fn has_image(&self) -> bool {
        image_formats()
            .iter()
            .any(|(f, _)| unsafe { IsClipboardFormatAvailable(*f) }.is_ok())
    }

    fn has_text(&self) -> bool {
        unsafe { IsClipboardFormatAvailable(CF_UNICODETEXT.0 as u32) }.is_ok()
    }

    /// Solo COPIA el bloque (con `OpenClipboard` acotado); parsear y codificar PNG es cosa del hilo de fondo.
    fn image(&self) -> Result<Option<RawImage>, String> {
        if !self.has_image() {
            return Ok(None);
        }
        let Some(_open) = Open::new() else {
            return Err(
                "No se pudo acceder al portapapeles de Windows (otra aplicación lo tiene abierto)"
                    .into(),
            );
        };
        for (fmt, kind) in image_formats() {
            if unsafe { IsClipboardFormatAvailable(fmt) }.is_err() {
                continue;
            }
            match read(fmt, MAX_RAW_BYTES) {
                Ok(bytes) if !bytes.is_empty() => return Ok(Some(RawImage { kind, bytes })),
                Ok(_) => continue,
                Err(size) => {
                    return Err(format!(
                        "La imagen del portapapeles es demasiado grande ({} MB)",
                        size >> 20
                    ))
                }
            }
        }
        Ok(None)
    }
}

/// Instala el portapapeles de Windows como el de la aplicación (idempotente; antes del primer uso).
pub fn install() {
    let _ = treeops::install_clipboard(Box::new(WinClipboard::default()));
}

#[cfg(test)]
mod tests {
    use super::*;
    use agm_core::tree::Root;

    /// Ida y vuelta por el portapapeles REAL de Windows (formato `CF_HDROP` + `Preferred DropEffect`).
    /// Ignorado por defecto: sobrescribe y vacía el portapapeles del usuario (regla: las pruebas no tocan
    /// su portapapeles). Ejecutar a mano con `cargo test -p agm-ui winclip -- --ignored` en una máquina de pruebas.
    #[test]
    #[ignore = "usa y vacía el portapapeles real del usuario"]
    fn ida_y_vuelta_por_el_portapapeles_real() {
        let c = WinClipboard::default();
        let items = vec![
            ClipItem {
                root: Root::Local {
                    path: r"C:\Users\Public".into(),
                },
                full: r"C:\Users\Public\ñandú b.txt".into(),
            },
            ClipItem {
                root: Root::Wsl {
                    distro: "Ubuntu".into(),
                    path: "/home/u".into(),
                },
                full: "/home/u/a b/ç.txt".into(),
            },
        ];
        let seq = c.set(items.clone(), true);
        assert!(seq != 0, "no se pudo abrir el portapapeles");
        assert!(c.has_items());
        assert_eq!(
            c.cut_pending().map(|c| c.items.len()),
            Some(2),
            "cortado y vigente"
        );
        let g = c.get().expect("hay archivos");
        assert!(g.cut && g.rejected.is_empty() && g.seq == seq);
        assert_eq!(g.items[0], items[0]);
        assert_eq!(
            (g.items[1].full.as_str(), &g.items[1].root),
            (
                "/home/u/a b/ç.txt",
                &Root::Wsl {
                    distro: "Ubuntu".into(),
                    path: "/home/u/a b".into()
                }
            )
        );
        // copiar: efecto 1
        c.set(items, false);
        assert!(!c.get().unwrap().cut);
        assert!(c.cut_pending().is_none());
        c.clear();
        assert!(c.get().is_none() && !c.has_items());
    }
}
