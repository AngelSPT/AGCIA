//! Toasts de Windows (story 31, FR-15, architecture §8.2): WinRT (`ToastNotificationManager`) con el AUMID `AGCIA`.
//!
//! - **Registro del AUMID** (idempotente, solo HKCU): `HKCU\Software\Classes\AppUserModelId\AGCIA` con `DisplayName` e `IconUri`
//!   (PNG de la marca copiado a `%LOCALAPPDATA%\AGCIA\agcia-128.png`). Se hace al primer aviso. `agcia --uninstall-notifications`
//!   lo deshace (borra la clave y el PNG); `agcia --register-notifications` lo crea sin esperar al primer aviso.
//! - **Activación en proceso** (plan A): el manejador `Activated` del `ToastNotification` llama a `on_activate`, que la vista
//!   convierte en `Command::Focus`. Los objetos se mantienen vivos en el hilo del anfitrión (sin ellos el manejador no se invoca).
//!   Si en la práctica no se dispara desde el centro de notificaciones, A12: protocolo `agcia://` (ver docs/stories/31).
//! - Un hilo dedicado, bloqueado en un canal (0 % CPU en reposo; NFR-6): ni temporizadores ni sondeos.
#[cfg(not(windows))]
use agm_core::notify::ToastRequest;
use std::sync::Arc;

/// Qué se activó: la pestaña de proyecto (`None` = sesión externa) y la sesión de Claude.
pub type OnActivate = Arc<dyn Fn(Option<String>, String) + Send + Sync>;

pub type Log = Arc<dyn Fn(String) + Send + Sync>;

/// «No molestar» (story 112, FR-88): ¿se deja pasar el aviso? Única decisión del estado `dnd`; el panel no se entera
/// (sigue mostrando el estado de las sesiones), solo se omite el toast de Windows.
pub fn allows(dnd: bool) -> bool {
    !dnd
}

/// Identificador de la aplicación en el centro de notificaciones.
pub const AUMID: &str = "AGCIA";

#[cfg(windows)]
pub use imp::{register, unregister, ToastHost};

#[cfg(not(windows))]
pub struct ToastHost;
#[cfg(not(windows))]
impl ToastHost {
    pub fn new(_on_activate: OnActivate, _log: Log) -> Self {
        ToastHost
    }
    pub fn remove(&self, _session: &str) {}
    pub fn show(&self, _r: ToastRequest) {
        let _ = allows(crate::settings_view::dnd());
    }
}
#[cfg(not(windows))]
pub fn register() -> Result<String, String> {
    Err("solo en Windows".into())
}
#[cfg(not(windows))]
pub fn unregister() -> Result<String, String> {
    Err("solo en Windows".into())
}

#[cfg(windows)]
mod imp {
    use super::{Log, OnActivate, AUMID};
    use agm_core::notify::{toast_tag, toast_xml, ToastRequest};
    use std::sync::mpsc::{channel, Sender};
    use windows::core::{w, HSTRING, PCWSTR};
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::Foundation::TypedEventHandler;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
        KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ,
    };
    use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};
    use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};

    const KEY: PCWSTR = w!("Software\\Classes\\AppUserModelId\\AGCIA");
    const ICON_PNG: &[u8] = include_bytes!("../../../brand/icons/agcia-128.png");
    /// Toasts vivos que se conservan (con su manejador `Activated`).
    const KEEP: usize = 24;

    fn icon_dir() -> Option<std::path::PathBuf> {
        std::env::var_os("LOCALAPPDATA").map(|d| std::path::PathBuf::from(d).join("AGCIA"))
    }

    fn set_sz(k: HKEY, name: PCWSTR, v: &str) -> Result<(), String> {
        let wide: Vec<u16> = v.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes =
            unsafe { std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2) };
        unsafe { RegSetValueExW(k, name, None, REG_SZ, Some(bytes)) }
            .ok()
            .map_err(|e| e.to_string())
    }

    /// Registra el AUMID en HKCU (idempotente: sobrescribe los mismos valores). Devuelve un resumen de lo escrito.
    pub fn register() -> Result<String, String> {
        let dir = icon_dir().ok_or("sin %LOCALAPPDATA%")?;
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let png = dir.join("agcia-128.png");
        if std::fs::read(&png).ok().as_deref() != Some(ICON_PNG) {
            std::fs::write(&png, ICON_PNG).map_err(|e| e.to_string())?;
        }
        let icon = png.to_string_lossy().to_string();
        let mut k = HKEY::default();
        unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                KEY,
                None,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_WRITE,
                None,
                &mut k,
                None,
            )
        }
        .ok()
        .map_err(|e| e.to_string())?;
        let r = set_sz(k, w!("DisplayName"), "AGCIA").and_then(|_| set_sz(k, w!("IconUri"), &icon));
        unsafe {
            let _ = RegCloseKey(k);
        }
        r.map(|_| format!("HKCU\\Software\\Classes\\AppUserModelId\\{AUMID}: DisplayName=AGCIA, IconUri={icon}"))
    }

    /// Deshace `register`: borra la clave del AUMID y el PNG (no toca nada más). Idempotente.
    pub fn unregister() -> Result<String, String> {
        let r = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, KEY) };
        // 2 = ERROR_FILE_NOT_FOUND: ya estaba retirado.
        if r.0 != 0 && r.0 != 2 {
            return Err(format!("RegDeleteTreeW: error {}", r.0));
        }
        if let Some(d) = icon_dir() {
            let _ = std::fs::remove_file(d.join("agcia-128.png"));
            let _ = std::fs::remove_dir(&d);
        }
        Ok(format!("clave HKCU\\Software\\Classes\\AppUserModelId\\{AUMID} y %LOCALAPPDATA%\\AGCIA retirados"))
    }

    fn show_one(
        r: &ToastRequest,
        on_activate: &OnActivate,
        keep: &mut Vec<ToastNotification>,
    ) -> windows::core::Result<()> {
        let xml = XmlDocument::new()?;
        xml.LoadXml(&HSTRING::from(toast_xml(r)))?;
        let toast = ToastNotification::CreateToastNotification(&xml)?;
        toast.SetTag(&HSTRING::from(toast_tag(&r.session_id)))?;
        toast.SetGroup(&HSTRING::from("agcia"))?;
        let (project, session, cb) = (r.project.clone(), r.session_id.clone(), on_activate.clone());
        toast.Activated(&TypedEventHandler::<
            ToastNotification,
            windows::core::IInspectable,
        >::new(move |_, _| {
            cb(project.clone(), session.clone());
            Ok(())
        }))?;
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(AUMID))?.Show(&toast)?;
        keep.push(toast);
        if keep.len() > KEEP {
            keep.remove(0);
        }
        Ok(())
    }

    enum Message {
        Show(ToastRequest),
        Remove(String),
    }

    fn remove_one(session: &str, keep: &mut Vec<ToastNotification>) -> windows::core::Result<()> {
        let tag = HSTRING::from(toast_tag(session));
        let app = HSTRING::from(AUMID);
        if let Some(i) = keep
            .iter()
            .position(|toast| toast.Tag().is_ok_and(|t| t == tag))
        {
            let toast = keep.remove(i);
            let _ = ToastNotificationManager::CreateToastNotifierWithId(&app)?.Hide(&toast);
        }
        ToastNotificationManager::History()?.RemoveGroupedTagWithId(
            &tag,
            &HSTRING::from("agcia"),
            &app,
        )
    }

    /// Anfitrión de toasts: un hilo propio (MTA) que posee los toasts vivos y duerme en un canal.
    pub struct ToastHost {
        tx: Sender<Message>,
    }

    impl ToastHost {
        pub fn new(on_activate: OnActivate, log: Log) -> Self {
            let (tx, rx) = channel::<Message>();
            let _ = std::thread::Builder::new()
                .name("agm-toast".into())
                .spawn(move || {
                    unsafe {
                        let _ = RoInitialize(RO_INIT_MULTITHREADED);
                    }
                    let mut keep: Vec<ToastNotification> = Vec::new();
                    let mut registered = false;
                    while let Ok(message) = rx.recv() {
                        let r = match message {
                            Message::Show(r) => r,
                            Message::Remove(session) => {
                                if registered {
                                    if let Err(e) = remove_one(&session, &mut keep) {
                                        log(format!("toast: no se pudo retirar: {e}"));
                                    }
                                }
                                continue;
                            }
                        };
                        if !registered {
                            match register() {
                                Ok(_) => registered = true,
                                Err(e) => log(format!("toast: no se pudo registrar el AUMID: {e}")),
                            }
                        }
                        if let Err(e) = show_one(&r, &on_activate, &mut keep) {
                            log(format!("toast: no se pudo mostrar: {e}"));
                        }
                    }
                });
            ToastHost { tx }
        }

        pub fn show(&self, r: ToastRequest) {
            if !super::allows(crate::settings_view::dnd()) {
                return;
            }
            let _ = self.tx.send(Message::Show(r));
        }

        pub fn remove(&self, session: &str) {
            let _ = self.tx.send(Message::Remove(session.to_owned()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::allows;

    #[test]
    fn no_molestar_decide_si_se_avisa() {
        assert!(allows(false));
        assert!(!allows(true));
    }

    #[test]
    fn el_estado_global_lo_gobierna_set_dnd() {
        crate::settings_view::set_dnd(true);
        assert!(!allows(crate::settings_view::dnd()));
        crate::settings_view::set_dnd(false);
        assert!(allows(crate::settings_view::dnd()));
    }
}
