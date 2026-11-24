//! Papelera de Windows (S73): `SHFileOperationW(FO_DELETE, FOF_ALLOWUNDO)`.
//! Sin diálogos (`FOF_SILENT | FOF_NOERRORUI | FOF_NOCONFIRMATION`): la confirmación la pide antes la UI.
//! Los archivos que no caben en la papelera se borran de forma definitiva (comportamiento de la API con
//! `FOF_NOCONFIRMATION`); la UI ya avisó de que eliminar es una acción destructiva.
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use windows::core::PCWSTR;
use windows::Win32::UI::Shell::{SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FO_DELETE, SHFILEOPSTRUCTW};

/// `\\?\C:\x` -> `C:\x` (la API de shell no admite el prefijo verbatim).
fn plain(p: &Path) -> PathBuf {
    PathBuf::from(super::display_path(p))
}

pub fn trash(paths: &[PathBuf]) -> Result<(), String> {
    // Lista de rutas separadas por NUL y terminada con doble NUL.
    let mut buf: Vec<u16> = Vec::new();
    for p in paths {
        buf.extend(plain(p).as_os_str().encode_wide());
        buf.push(0);
    }
    buf.push(0);
    let mut op = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: PCWSTR(buf.as_ptr()),
        fFlags: (FOF_ALLOWUNDO.0 | FOF_NOCONFIRMATION.0 | FOF_NOERRORUI.0 | FOF_SILENT.0) as u16,
        ..Default::default()
    };
    // SAFETY: `buf` vive durante la llamada y está doblemente terminado en NUL; `op` es una estructura válida.
    let rc = unsafe { SHFileOperationW(&mut op) };
    if rc != 0 {
        return Err(format!("SHFileOperationW devolvió {rc:#x}"));
    }
    if op.fAnyOperationsAborted.as_bool() {
        return Err("operación abortada por el shell".into());
    }
    Ok(())
}
