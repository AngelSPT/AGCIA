//! Story 98 (FR-114, architecture §15): «Abrir con» del árbol. Núcleo puro (validación de la ruta, extensión, fusión de
//! manejadores) testeable en WSL/Linux, y parte Win32 bajo `cfg(windows)` (enumeración con `SHAssocEnumHandlers`, lanzamiento
//! con `IAssocHandler::Invoke` sobre un `IDataObject`, diálogo nativo `SHOpenWithDialog`). Nunca `cmd`/`start`: la ruta viaja
//! como objeto del shell (R73). Cada llamada Win32 corre en su propio hilo corto con COM STA (R71); ningún objeto COM
//! cruza hilos.
use crate::treeops::{self, ClipItem};

/// Identificador de la aplicación predeterminada (se lanza con `ShellExecuteExW "open"`, sin parámetros).
pub const DEFAULT_ID: &str = "@default";
/// Tope de manejadores listados (R69).
pub const MAX_HANDLERS: usize = 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpenWithError {
    /// Ruta vacía.
    Empty,
    /// Ruta con NUL.
    Nul,
    /// Ruta no absoluta.
    NotAbsolute,
    /// No existe o no es un archivo regular (carpeta, enlace a carpeta, borrado).
    NotAFile(String),
    /// El manejador elegido ya no está registrado.
    HandlerGone,
    /// Solo hay «Abrir con» en Windows.
    Unsupported,
    /// Falló la llamada al sistema.
    Os(String),
}

impl std::fmt::Display for OpenWithError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OpenWithError::Empty => write!(f, "ruta vacía"),
            OpenWithError::Nul => write!(f, "la ruta contiene un carácter nulo"),
            OpenWithError::NotAbsolute => write!(f, "la ruta no es absoluta"),
            OpenWithError::NotAFile(e) => write!(f, "no se puede abrir: {e}"),
            OpenWithError::HandlerGone => write!(f, "la aplicación ya no está disponible"),
            OpenWithError::Unsupported => write!(f, "solo disponible en Windows"),
            OpenWithError::Os(e) => write!(f, "{e}"),
        }
    }
}

/// Archivo sobre el que se actúa: ruta de Windows (UNC `\\wsl.localhost\<distro>\…` para WSL) y su extensión.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenTarget {
    pub path: String,
    /// Con punto y en minúsculas; `""` sin extensión.
    pub ext: String,
}

impl OpenTarget {
    pub fn from_item(it: &ClipItem) -> Result<OpenTarget, OpenWithError> {
        if it.full.is_empty() {
            return Err(OpenWithError::Empty);
        }
        if it.full.contains('\0') {
            return Err(OpenWithError::Nul);
        }
        if matches!(it.root, crate::tree::Root::Wsl { .. }) && !it.full.starts_with('/') {
            return Err(OpenWithError::NotAbsolute);
        }
        let path = treeops::to_windows_path(it);
        if !is_abs_windows(&path) {
            return Err(OpenWithError::NotAbsolute);
        }
        let ext = ext_of(&path);
        Ok(OpenTarget { path, ext })
    }
}

fn is_abs_windows(p: &str) -> bool {
    let b = p.as_bytes();
    (b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/'))
        || p.starts_with(r"\\")
}

/// Extensión del último componente, con punto y en minúsculas; `""` sin extensión (`.gitignore` tampoco tiene).
pub fn ext_of(path: &str) -> String {
    let name = path.rsplit(['\\', '/']).next().unwrap_or("");
    match name.rfind('.') {
        Some(i) if i > 0 && i + 1 < name.len() => name[i..].to_lowercase(),
        _ => String::new(),
    }
}

/// Aplicación que puede abrir el archivo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Handler {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

/// Predeterminada primero y recomendadas después, sin duplicados (por `id` o por nombre, sin distinguir mayúsculas) y con
/// tope [`MAX_HANDLERS`].
pub fn merge(default: Option<Handler>, recommended: Vec<Handler>) -> Vec<Handler> {
    let mut out: Vec<Handler> = Vec::new();
    for h in default.into_iter().chain(recommended) {
        let dup = out.iter().any(|o| {
            o.id.eq_ignore_ascii_case(&h.id) || o.name.to_lowercase() == h.name.to_lowercase()
        });
        if !dup && !h.name.trim().is_empty() && out.len() < MAX_HANDLERS {
            out.push(h);
        }
    }
    out
}

/// Resultado de «Elegir otra aplicación…».
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choose {
    Launched,
    Cancelled,
}

/// QA 98 (D1): extensiones que el shell EJECUTA con el verbo «open» (programas, scripts, accesos directos, instaladores).
/// «Abrir con» no debe lanzar «la predeterminada» sobre ellas (un clic en un archivo del árbol no ejecuta código); se
/// pueden seguir abriendo con una aplicación recomendada o con «Elegir otra aplicación…» (eligiéndola el usuario).
pub fn is_executable_ext(ext: &str) -> bool {
    const EXEC: &[&str] = &[
        ".exe",
        ".com",
        ".bat",
        ".cmd",
        ".scr",
        ".pif",
        ".msi",
        ".msp",
        ".mst",
        ".vbs",
        ".vbe",
        ".js",
        ".jse",
        ".wsf",
        ".wsh",
        ".hta",
        ".cpl",
        ".lnk",
        ".url",
        ".reg",
        ".jar",
        ".ps1",
        ".psm1",
        ".msc",
        ".appref-ms",
        ".application",
        ".gadget",
        ".scf",
        ".settingcontent-ms",
        ".appx",
        ".msix",
        ".appxbundle",
        ".msixbundle",
        ".diagcab",
        ".inf",
        ".sct",
        ".chm",
    ];
    EXEC.contains(&ext.to_lowercase().as_str())
}

/// Enumera las aplicaciones de `t` (predeterminada + recomendadas). Bloqueante: llamar desde un hilo de fondo.
pub fn list_handlers(t: &OpenTarget) -> Result<Vec<Handler>, OpenWithError> {
    let mut v = imp::list(t)?;
    if is_executable_ext(&t.ext) {
        v.retain(|h| !h.is_default);
    }
    Ok(v)
}

/// Abre `t` con el manejador `id` ([`DEFAULT_ID`] = predeterminada). Bloqueante.
pub fn invoke(t: &OpenTarget, id: &str) -> Result<(), OpenWithError> {
    if id == DEFAULT_ID && is_executable_ext(&t.ext) {
        return Err(OpenWithError::NotAFile(
            "no se ejecutan programas ni scripts desde «Abrir con»".into(),
        ));
    }
    imp::invoke(t, id)
}

/// Diálogo nativo «Abrir con» (modal, propietario `hwnd`, 0 = sin propietario). Cancelar no es error. Bloqueante.
pub fn choose_other(t: &OpenTarget, hwnd: isize) -> Result<Choose, OpenWithError> {
    imp::choose(t, hwnd)
}

/// Revalida justo antes de lanzar (R74): existe y es un archivo regular (sigue enlaces: un enlace a carpeta se rechaza).
pub fn check_is_file(path: &str) -> Result<(), OpenWithError> {
    match std::fs::metadata(path) {
        Ok(m) if m.is_file() => Ok(()),
        Ok(_) => Err(OpenWithError::NotAFile("no es un archivo".into())),
        Err(e) => Err(OpenWithError::NotAFile(e.to_string())),
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use windows::core::{w, HSTRING, PCWSTR, PWSTR};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{
        CoInitializeEx, CoTaskMemFree, CoUninitialize, IDataObject, COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::{
        AssocQueryStringW, BHID_DataObject, IAssocHandler, IShellItem, SHAssocEnumHandlers,
        SHCreateItemFromParsingName, SHOpenWithDialog, ShellExecuteExW, ASSOCF_NONE,
        ASSOCSTR_EXECUTABLE, ASSOCSTR_FRIENDLYAPPNAME, ASSOC_FILTER_RECOMMENDED,
        OAIF_ALLOW_REGISTRATION, OAIF_EXEC, OPENASINFO, SEE_MASK_FLAG_NO_UI, SHELLEXECUTEINFOW,
    };
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    struct ComGuard(bool);
    impl ComGuard {
        fn new() -> Self {
            // S_OK / S_FALSE: hay que descargar; RPC_E_CHANGED_MODE: no.
            Self(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok())
        }
    }
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    /// Ejecuta `f` en un hilo corto con COM STA (R71).
    fn on_sta<T: Send + 'static>(
        f: impl FnOnce() -> Result<T, OpenWithError> + Send + 'static,
    ) -> Result<T, OpenWithError> {
        std::thread::Builder::new()
            .name("agm-openwith".into())
            .spawn(move || {
                let _g = ComGuard::new();
                f()
            })
            .map_err(|e| OpenWithError::Os(e.to_string()))?
            .join()
            .unwrap_or_else(|_| Err(OpenWithError::Os("fallo interno de «Abrir con»".into())))
    }

    fn os<E: std::fmt::Display>(what: &str, e: E) -> OpenWithError {
        OpenWithError::Os(format!("{what}: {e}"))
    }

    fn take(p: PWSTR) -> String {
        if p.is_null() {
            return String::new();
        }
        let s = unsafe { p.to_string() }.unwrap_or_default();
        unsafe { CoTaskMemFree(Some(p.0 as *const _)) };
        s
    }

    fn assoc_str(ext: &str, what: windows::Win32::UI::Shell::ASSOCSTR) -> Option<String> {
        if ext.is_empty() {
            return None;
        }
        let mut buf = [0u16; 520];
        let mut len = buf.len() as u32;
        unsafe {
            AssocQueryStringW(
                ASSOCF_NONE,
                what,
                &HSTRING::from(ext),
                None,
                Some(PWSTR(buf.as_mut_ptr())),
                &mut len,
            )
        }
        .ok()
        .ok()?;
        let n = (len as usize).saturating_sub(1).min(buf.len());
        let s = String::from_utf16_lossy(&buf[..n]);
        (!s.is_empty()).then_some(s)
    }

    /// Recomendadas de `ext` como `(id, nombre, manejador COM)`; solo viven en el hilo que las creó.
    fn recommended(ext: &str) -> Result<Vec<(String, String, IAssocHandler)>, OpenWithError> {
        let en = unsafe { SHAssocEnumHandlers(&HSTRING::from(ext), ASSOC_FILTER_RECOMMENDED) }
            .map_err(|e| os("SHAssocEnumHandlers", e))?;
        let mut out = Vec::new();
        loop {
            let mut one: [Option<IAssocHandler>; 1] = [None];
            let mut got = 0u32;
            let hr = unsafe { en.Next(&mut one, Some(&mut got)) };
            let Some(h) = one[0].take().filter(|_| got == 1 && hr.is_ok()) else {
                break;
            };
            let name = unsafe { h.GetUIName() }.map(take).unwrap_or_default();
            let id = unsafe { h.GetName() }.map(take).unwrap_or_default();
            if name.trim().is_empty() || id.is_empty() {
                continue; // R69: manejadores de Tienda sin nombre
            }
            out.push((id, name, h));
            if out.len() >= MAX_HANDLERS * 2 {
                break;
            }
        }
        Ok(out)
    }

    pub fn list(t: &OpenTarget) -> Result<Vec<Handler>, OpenWithError> {
        let t = t.clone();
        on_sta(move || {
            if t.ext.is_empty() {
                return Ok(Vec::new());
            }
            let default = assoc_str(&t.ext, ASSOCSTR_FRIENDLYAPPNAME).map(|name| Handler {
                id: DEFAULT_ID.into(),
                name,
                is_default: true,
            });
            let exe = assoc_str(&t.ext, ASSOCSTR_EXECUTABLE);
            let rec: Vec<Handler> = recommended(&t.ext)?
                .into_iter()
                .filter(|(id, _, _)| exe.as_ref().is_none_or(|e| !e.eq_ignore_ascii_case(id)))
                .map(|(id, name, _)| Handler {
                    id,
                    name,
                    is_default: false,
                })
                .collect();
            Ok(merge(default, rec))
        })
    }

    pub fn invoke(t: &OpenTarget, id: &str) -> Result<(), OpenWithError> {
        let (t, id) = (t.clone(), id.to_string());
        on_sta(move || {
            check_is_file(&t.path)?;
            if id == DEFAULT_ID {
                let file = HSTRING::from(t.path.as_str());
                let mut info = SHELLEXECUTEINFOW {
                    cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
                    fMask: SEE_MASK_FLAG_NO_UI,
                    lpVerb: w!("open"),
                    lpFile: PCWSTR(file.as_ptr()),
                    nShow: SW_SHOWNORMAL.0,
                    ..Default::default()
                };
                return unsafe { ShellExecuteExW(&mut info) }.map_err(|e| os("ShellExecuteExW", e));
            }
            let h = recommended(&t.ext)?
                .into_iter()
                .find(|(i, _, _)| *i == id)
                .ok_or(OpenWithError::HandlerGone)?
                .2;
            let item: IShellItem =
                unsafe { SHCreateItemFromParsingName(&HSTRING::from(t.path.as_str()), None) }
                    .map_err(|e| os("SHCreateItemFromParsingName", e))?;
            let data: IDataObject = unsafe { item.BindToHandler(None, &BHID_DataObject) }
                .map_err(|e| os("BindToHandler", e))?;
            unsafe { h.Invoke(&data) }.map_err(|e| os("Invoke", e))
        })
    }

    pub fn choose(t: &OpenTarget, hwnd: isize) -> Result<Choose, OpenWithError> {
        let t = t.clone();
        on_sta(move || {
            check_is_file(&t.path)?;
            let file = HSTRING::from(t.path.as_str());
            let info = OPENASINFO {
                pcszFile: PCWSTR(file.as_ptr()),
                pcszClass: PCWSTR::null(),
                oaifInFlags: OAIF_EXEC | OAIF_ALLOW_REGISTRATION,
            };
            let owner = (hwnd != 0).then_some(HWND(hwnd as *mut _));
            match unsafe { SHOpenWithDialog(owner, &info) } {
                Ok(()) => Ok(Choose::Launched),
                // HRESULT_FROM_WIN32(ERROR_CANCELLED)
                Err(e) if e.code().0 as u32 == 0x8007_04C7 => Ok(Choose::Cancelled),
                Err(e) => Err(os("SHOpenWithDialog", e)),
            }
        })
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;
    pub fn list(_: &OpenTarget) -> Result<Vec<Handler>, OpenWithError> {
        Err(OpenWithError::Unsupported)
    }
    pub fn invoke(_: &OpenTarget, _: &str) -> Result<(), OpenWithError> {
        Err(OpenWithError::Unsupported)
    }
    pub fn choose(_: &OpenTarget, _: isize) -> Result<Choose, OpenWithError> {
        Err(OpenWithError::Unsupported)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::Root;

    fn local(p: &str) -> ClipItem {
        ClipItem {
            root: Root::Local {
                path: r"C:\p".into(),
            },
            full: p.into(),
        }
    }
    fn wsl(p: &str) -> ClipItem {
        ClipItem {
            root: Root::Wsl {
                distro: "Ubuntu".into(),
                path: "/home/a".into(),
            },
            full: p.into(),
        }
    }
    fn h(id: &str, name: &str, d: bool) -> Handler {
        Handler {
            id: id.into(),
            name: name.into(),
            is_default: d,
        }
    }

    #[test]
    fn from_item_windows_y_wsl_dan_ruta_windows() {
        let t = OpenTarget::from_item(&local(r"C:\p\A.TXT")).unwrap();
        assert_eq!((t.path.as_str(), t.ext.as_str()), (r"C:\p\A.TXT", ".txt"));
        let t = OpenTarget::from_item(&wsl("/home/a/x y.md")).unwrap();
        assert_eq!(t.path, r"\\wsl.localhost\Ubuntu\home\a\x y.md");
        assert_eq!(t.ext, ".md");
    }

    #[test]
    fn from_item_rechaza_vacia_nul_y_no_absoluta() {
        assert_eq!(OpenTarget::from_item(&local("")), Err(OpenWithError::Empty));
        assert_eq!(
            OpenTarget::from_item(&local("C:\\a\0.txt")),
            Err(OpenWithError::Nul)
        );
        assert_eq!(
            OpenTarget::from_item(&local("a.txt")),
            Err(OpenWithError::NotAbsolute)
        );
        assert_eq!(
            OpenTarget::from_item(&local(r"\a.txt")),
            Err(OpenWithError::NotAbsolute)
        );
        assert_eq!(
            OpenTarget::from_item(&wsl("rel/a.txt")),
            Err(OpenWithError::NotAbsolute)
        );
    }

    #[test]
    fn nombres_con_metacaracteres_pasan_intactos_r73() {
        let n = "a b&c%d;e'f^g!ñ.txt";
        let t = OpenTarget::from_item(&local(&format!(r"C:\p\{n}"))).unwrap();
        assert!(t.path.ends_with(n));
        assert_eq!(t.ext, ".txt");
        let t = OpenTarget::from_item(&wsl(&format!("/home/a/{n}"))).unwrap();
        assert!(t.path.ends_with(n));
    }

    #[test]
    fn ext_de() {
        assert_eq!(ext_of(r"C:\a\B.PnG"), ".png");
        assert_eq!(ext_of(r"C:\a\Makefile"), "");
        assert_eq!(ext_of(r"C:\a\.gitignore"), "");
        assert_eq!(ext_of(r"C:\a.d\x"), "");
        assert_eq!(ext_of(r"C:\a\x."), "");
        assert_eq!(ext_of("/a/b.tar.gz"), ".gz");
    }

    #[test]
    fn merge_predeterminada_primero_sin_duplicados_y_con_tope() {
        let v = merge(
            Some(h(DEFAULT_ID, "Bloc de notas", true)),
            vec![
                h("a.exe", "Code", false),
                h("A.EXE", "Otro", false),
                h("b.exe", "bloc de notas", false),
                h("c.exe", "  ", false),
            ],
        );
        assert_eq!(
            v.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(),
            ["Bloc de notas", "Code"]
        );
        assert!(v[0].is_default);
        assert!(merge(None, vec![]).is_empty());
        let many: Vec<Handler> = (0..50)
            .map(|i| h(&format!("{i}"), &format!("n{i}"), false))
            .collect();
        assert_eq!(merge(None, many).len(), MAX_HANDLERS);
    }

    #[test]
    fn check_is_file_rechaza_carpeta_y_borrado() {
        let d = std::env::temp_dir().join(format!("agm-ow-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("a b&c.txt");
        std::fs::write(&f, b"x").unwrap();
        assert!(check_is_file(f.to_str().unwrap()).is_ok());
        assert!(matches!(
            check_is_file(d.to_str().unwrap()),
            Err(OpenWithError::NotAFile(_))
        ));
        std::fs::remove_file(&f).unwrap();
        assert!(matches!(
            check_is_file(f.to_str().unwrap()),
            Err(OpenWithError::NotAFile(_))
        ));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn qa98_ejecutables_no_se_lanzan_con_la_predeterminada() {
        for e in [
            ".exe", ".BAT", ".lnk", ".url", ".ps1", ".msi", ".cmd", ".js",
        ] {
            assert!(is_executable_ext(e), "{e}");
        }
        for e in [".txt", ".png", ".md", "", ".rs"] {
            assert!(!is_executable_ext(e), "{e}");
        }
        let t = OpenTarget {
            path: r"C:\p\x.exe".into(),
            ext: ".exe".into(),
        };
        assert!(matches!(
            invoke(&t, DEFAULT_ID),
            Err(OpenWithError::NotAFile(_))
        ));
    }

    #[test]
    fn display_de_errores() {
        assert_eq!(
            OpenWithError::Unsupported.to_string(),
            "solo disponible en Windows"
        );
        assert!(OpenWithError::NotAFile("x".into())
            .to_string()
            .contains('x'));
    }

    #[cfg(not(windows))]
    #[test]
    fn fuera_de_windows_es_unsupported() {
        let t = OpenTarget {
            path: "/x".into(),
            ext: ".txt".into(),
        };
        assert_eq!(list_handlers(&t), Err(OpenWithError::Unsupported));
        assert_eq!(invoke(&t, DEFAULT_ID), Err(OpenWithError::Unsupported));
        assert_eq!(choose_other(&t, 0), Err(OpenWithError::Unsupported));
    }
}
