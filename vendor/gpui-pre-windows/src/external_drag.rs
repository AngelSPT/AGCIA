// AGM PATCH (story 49): arrastre de archivos DESDE la ventana hacia otras apps (Explorador...).
//
// GPUI core ya trae el protocolo (`external_drag_payload`, `PlatformWindow::start_external_drag`, y los eventos
// `FileDropEvent::*` para devolver el arrastre al origen), pero el backend de Windows no lo implementaba. `DoDragDrop` es
// MODAL (bombea sus propios mensajes), asi que NUNCA se llama desde dentro del manejador de un evento de GPUI (el
// callback `input` esta tomado y se rompe la reentrada): `start_external_drag` solo deja las rutas en una cola del hilo
// y manda un mensaje a la ventana (`WM_GPUI_START_EXTERNAL_DRAG`); `DoDragDrop` corre al despachar ese mensaje, ya fuera de
// cualquier manejador. Al volver se envia `FileDropEvent::Ended` para que el core libere el arrastre.
use std::{cell::RefCell, path::PathBuf};

use windows::{
    Win32::{
        Foundation::*,
        System::{Com::*, Memory::*, Ole::*, SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS}},
        UI::Shell::SHCreateStdEnumFmtEtc,
    },
    core::*,
};

thread_local! {
    static PENDING: RefCell<Option<Vec<PathBuf>>> = const { RefCell::new(None) };
}

/// Deja las rutas para el mensaje; `false` si no hay nada que arrastrar o ya hay un arrastre pendiente.
pub(crate) fn queue(paths: Vec<PathBuf>) -> bool {
    if paths.is_empty() {
        return false;
    }
    PENDING.with(|p| {
        let mut p = p.borrow_mut();
        if p.is_some() {
            return false;
        }
        *p = Some(paths);
        true
    })
}

pub(crate) fn take() -> Option<Vec<PathBuf>> {
    PENDING.with(|p| p.borrow_mut().take())
}

/// `DROPFILES{pFiles=20, pt, fNC=0, fWide=1}` + lista UTF-16 doble-nul.
fn hdrop_bytes(paths: &[PathBuf]) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(&20u32.to_le_bytes());
    b.extend_from_slice(&[0u8; 8]);
    b.extend_from_slice(&0u32.to_le_bytes());
    b.extend_from_slice(&1u32.to_le_bytes());
    for p in paths {
        for u in p.to_string_lossy().encode_utf16() {
            b.extend_from_slice(&u.to_le_bytes());
        }
        b.extend_from_slice(&[0, 0]);
    }
    b.extend_from_slice(&[0, 0]);
    b
}

fn hdrop_format() -> FORMATETC {
    FORMATETC {
        cfFormat: CF_HDROP.0,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    }
}

#[implement(IDataObject)]
struct FileDataObject {
    hdrop: Vec<u8>,
}

#[allow(non_snake_case)]
impl IDataObject_Impl for FileDataObject_Impl {
    fn GetData(&self, pformatetcin: *const FORMATETC) -> Result<STGMEDIUM> {
        let f = unsafe { &*pformatetcin };
        if f.cfFormat != CF_HDROP.0 || f.tymed & (TYMED_HGLOBAL.0 as u32) == 0 {
            return Err(DV_E_FORMATETC.into());
        }
        unsafe {
            let h = GlobalAlloc(GMEM_MOVEABLE, self.hdrop.len())?;
            let p = GlobalLock(h);
            if p.is_null() {
                let _ = GlobalFree(Some(h));
                return Err(E_OUTOFMEMORY.into());
            }
            std::ptr::copy_nonoverlapping(self.hdrop.as_ptr(), p as *mut u8, self.hdrop.len());
            let _ = GlobalUnlock(h);
            let mut m = STGMEDIUM::default();
            m.tymed = TYMED_HGLOBAL.0 as u32;
            m.u.hGlobal = h;
            Ok(m)
        }
    }
    fn GetDataHere(&self, _: *const FORMATETC, _: *mut STGMEDIUM) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn QueryGetData(&self, pformatetc: *const FORMATETC) -> HRESULT {
        let f = unsafe { &*pformatetc };
        if f.cfFormat == CF_HDROP.0 && f.tymed & (TYMED_HGLOBAL.0 as u32) != 0 && f.dwAspect == DVASPECT_CONTENT.0 {
            S_OK
        } else {
            DV_E_FORMATETC
        }
    }
    fn GetCanonicalFormatEtc(&self, _: *const FORMATETC, pout: *mut FORMATETC) -> HRESULT {
        unsafe { (*pout).ptd = std::ptr::null_mut() };
        DATA_S_SAMEFORMATETC
    }
    fn SetData(&self, _: *const FORMATETC, _: *const STGMEDIUM, _: BOOL) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn EnumFormatEtc(&self, dwdirection: u32) -> Result<IEnumFORMATETC> {
        if dwdirection != DATADIR_GET.0 as u32 {
            return Err(E_NOTIMPL.into());
        }
        unsafe { SHCreateStdEnumFmtEtc(&[hdrop_format()]) }
    }
    fn DAdvise(&self, _: *const FORMATETC, _: u32, _: Ref<'_, IAdviseSink>) -> Result<u32> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }
    fn DUnadvise(&self, _: u32) -> Result<()> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }
    fn EnumDAdvise(&self) -> Result<IEnumSTATDATA> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }
}

#[implement(IDropSource)]
struct FileDropSource;

#[allow(non_snake_case)]
impl IDropSource_Impl for FileDropSource_Impl {
    fn QueryContinueDrag(&self, fescapepressed: BOOL, grfkeystate: MODIFIERKEYS_FLAGS) -> HRESULT {
        if fescapepressed.as_bool() {
            DRAGDROP_S_CANCEL
        } else if grfkeystate.0 & MK_LBUTTON.0 == 0 {
            DRAGDROP_S_DROP
        } else {
            S_OK
        }
    }
    fn GiveFeedback(&self, _: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

/// Arrastre modal con efecto COPIAR (el origen nunca se mueve ni se borra). Devuelve cuando se suelta o se cancela.
pub(crate) fn run(paths: &[PathBuf]) {
    let data: IDataObject = FileDataObject { hdrop: hdrop_bytes(paths) }.into();
    let source: IDropSource = FileDropSource.into();
    let mut effect = DROPEFFECT_NONE;
    unsafe {
        let _ = DoDragDrop(&data, &source, DROPEFFECT_COPY, &mut effect);
    }
}
