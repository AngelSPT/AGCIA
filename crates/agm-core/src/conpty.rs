//! ConPTY (ruta a) con el par empaquetado `conpty.dll` + `OpenConsole.exe` (S12, no versionados: `scripts/fetch-conpty.sh`).
//! Lanza `wsl.exe -d <distro> --exec [bash -c cd…] <argv>` dentro de la pseudoconsola (ver `wsl.rs`). Código propio (spike), no del terminal de Zed.
use crate::diag::LockOk;
use crate::pty::{OnData, OnExit, PtyIo, SharedPty, Spec};
use crate::ptywriter::WriteQueue;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Once};
use windows::core::{PCSTR, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HMODULE};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Pipes::CreatePipe;
use windows::Win32::System::Threading::*;

#[repr(C)]
#[derive(Clone, Copy)]
struct Coord {
    x: i16,
    y: i16,
}
type FnCreate = unsafe extern "system" fn(Coord, HANDLE, HANDLE, u32, *mut isize) -> i32;
type FnResize = unsafe extern "system" fn(isize, Coord) -> i32;
type FnClose = unsafe extern "system" fn(isize);

pub struct ConptyApi {
    create: FnCreate,
    resize: FnResize,
    close: FnClose,
    pub dll_path: PathBuf,
}
unsafe impl Send for ConptyApi {}
unsafe impl Sync for ConptyApi {}

/// Busca `conpty.dll` (con `OpenConsole.exe` al lado): `AGM_CONPTY_DIR`, junto al exe (y su padre, para tests/examples),
/// y `vendor/conpty` del workspace.
pub fn find_conpty_dir() -> Option<PathBuf> {
    let mut c: Vec<PathBuf> = vec![];
    if let Ok(d) = std::env::var("AGM_CONPTY_DIR") {
        c.push(d.into());
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(p) = exe.parent() {
            c.push(p.to_path_buf());
            if let Some(pp) = p.parent() {
                c.push(pp.to_path_buf());
            }
        }
    }
    c.push(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor/conpty"));
    c.into_iter()
        .find(|d| d.join("conpty.dll").exists() && d.join("OpenConsole.exe").exists())
}

impl ConptyApi {
    /// Carga EXACTAMENTE el `conpty.dll` empaquetado (ruta absoluta), nunca el de System32.
    #[allow(clippy::missing_transmute_annotations)]
    pub fn load() -> std::io::Result<Arc<ConptyApi>> {
        let dir = find_conpty_dir().ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "falta conpty.dll/OpenConsole.exe: ejecuta scripts/fetch-conpty.sh",
            )
        })?;
        let dll = std::fs::canonicalize(dir.join("conpty.dll"))?;
        let s = dll
            .to_string_lossy()
            .trim_start_matches(r"\\?\")
            .to_string();
        let wide: Vec<u16> = s.encode_utf16().chain(Some(0)).collect();
        unsafe {
            let m: HMODULE = LoadLibraryW(PCWSTR(wide.as_ptr()))
                .map_err(|e| std::io::Error::other(format!("LoadLibrary {s}: {e}")))?;
            let f = |name: &'static [u8]| {
                GetProcAddress(m, PCSTR(name.as_ptr())).ok_or_else(|| {
                    std::io::Error::other(format!("export {}", String::from_utf8_lossy(name)))
                })
            };
            Ok(Arc::new(ConptyApi {
                create: std::mem::transmute(f(b"ConptyCreatePseudoConsole\0")?),
                resize: std::mem::transmute(f(b"ConptyResizePseudoConsole\0")?),
                close: std::mem::transmute(f(b"ConptyClosePseudoConsole\0")?),
                dll_path: PathBuf::from(s),
            }))
        }
    }
}

pub struct ConPty {
    api: Arc<ConptyApi>,
    hpc: isize,
    /// Cola hacia el hilo escritor (story 91): `write` nunca bloquea (el `File` de entrada es del hilo escritor).
    writer: Arc<WriteQueue>,
    /// Handle del proceso hijo; `None` cuando ya terminó y se cerró (protege TerminateProcess tras el cierre).
    process: Mutex<Option<isize>>,
    exit: Mutex<Option<i64>>,
    hpc_closed: Once,
}
unsafe impl Send for ConPty {}
unsafe impl Sync for ConPty {}

impl ConPty {
    fn close_hpc(&self) {
        self.hpc_closed
            .call_once(|| unsafe { (self.api.close)(self.hpc) });
    }
}

impl PtyIo for ConPty {
    fn write(&self, d: &[u8]) {
        self.writer.push_key(d);
    }
    fn try_write_paste(&self, d: &[u8]) -> bool {
        self.writer.try_push_paste(d)
    }
    fn try_write_prompt(&self, data: &[u8], ack: Box<dyn FnOnce(bool) + Send>) -> bool {
        self.exit_code().is_none() && self.writer.try_push_prompt(data, ack)
    }
    fn try_write_remote(
        &self,
        data: &[u8],
        lease: crate::pty::InputLease,
        ack: Box<dyn FnOnce(bool) + Send>,
    ) -> bool {
        self.exit_code().is_none() && self.writer.try_push_remote(data, lease, ack)
    }
    fn write_paste(&self, d: &[u8]) {
        self.writer.push_paste(d);
    }
    fn resize(&self, c: u16, r: u16) {
        if !self.hpc_closed.is_completed() {
            // acotado a 1..=32767: el cast a i16 con 0 o >32767 daría una pseudoconsola inválida
            let (c, r) = (c.clamp(1, 32767), r.clamp(1, 32767));
            unsafe {
                (self.api.resize)(
                    self.hpc,
                    Coord {
                        x: c as i16,
                        y: r as i16,
                    },
                )
            };
        }
    }
    fn close(&self) {
        if let Some(h) = *self.process.lock_ok() {
            unsafe {
                let _ = TerminateProcess(HANDLE(h as *mut _), 1);
            }
        }
        // cerrar la cola (el hilo escritor termina; un `write_all` bloqueado falla al cerrarse la pseudoconsola) y la
        // pseudoconsola; el hilo lector sigue drenando hasta EOF
        self.writer.close();
        self.close_hpc();
    }
    fn exit_code(&self) -> Option<i64> {
        *self.exit.lock_ok()
    }
}

impl Drop for ConPty {
    fn drop(&mut self) {
        self.close();
    }
}

/// Línea de comandos Windows para un `Spec` (siempre `--exec`, sin shell; ver [`crate::wsl`]).
pub fn wsl_cmdline(spec: &Spec) -> String {
    crate::wsl::exec_cmdline(&spec.distro, &spec.cwd, &spec.argv)
}

/// Comprueba que `cwd` (ruta Linux; vacío = por defecto) existe y es un directorio en la distro.
/// `/mnt/<unidad>/...` se resuelve en el lado Windows (rápido); el resto con `wsl.exe -- test -d`.
pub fn validate_cwd(distro: &str, cwd: &str) -> std::io::Result<()> {
    if cwd.is_empty() {
        return Ok(());
    }
    let notfound = || {
        std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("el directorio no existe: {cwd}"),
        )
    };
    let b = cwd.as_bytes();
    if b.len() >= 6
        && cwd.starts_with("/mnt/")
        && b[5].is_ascii_alphabetic()
        && (b.len() == 6 || b[6] == b'/')
    {
        let rest = cwd[6..].replace('/', "\\");
        let win = format!(
            "{}:{}",
            (b[5] as char).to_ascii_uppercase(),
            if rest.is_empty() {
                "\\".to_string()
            } else {
                rest
            }
        );
        return if Path::new(&win).is_dir() {
            Ok(())
        } else {
            Err(notfound())
        };
    }
    if crate::wsl::has_control(cwd) {
        return Err(notfound());
    }
    let st = crate::wsl::exec_command(distro, &["test", "-d", cwd]).status()?;
    if st.success() {
        Ok(())
    } else {
        Err(notfound())
    }
}

impl ConPty {
    pub fn open(
        api: &Arc<ConptyApi>,
        spec: &Spec,
        on_data: OnData,
        on_exit: OnExit,
    ) -> std::io::Result<SharedPty> {
        // QA 04 obs. 4: validar el cwd antes de abrir (wsl.exe caería a `/` con solo un aviso en la rejilla).
        validate_cwd(&spec.distro, &spec.cwd)?;
        let (cols, rows) = (spec.cols.clamp(1, 32767), spec.rows.clamp(1, 32767));
        Self::open_cmdline(api, cols, rows, &wsl_cmdline(spec), on_data, on_exit)
    }

    /// Variante con línea de comandos Windows arbitraria (tests).
    pub fn open_cmdline(
        api: &Arc<ConptyApi>,
        cols: u16,
        rows: u16,
        cmdline: &str,
        mut on_data: OnData,
        on_exit: OnExit,
    ) -> std::io::Result<SharedPty> {
        use std::os::windows::io::{FromRawHandle, RawHandle};
        let werr =
            |what: &str, e: windows::core::Error| std::io::Error::other(format!("{what}: {e}"));
        unsafe {
            let (mut in_r, mut in_w, mut out_r, mut out_w) = (
                HANDLE::default(),
                HANDLE::default(),
                HANDLE::default(),
                HANDLE::default(),
            );
            CreatePipe(&mut in_r, &mut in_w, None, 0).map_err(|e| werr("CreatePipe", e))?;
            CreatePipe(&mut out_r, &mut out_w, None, 0).map_err(|e| werr("CreatePipe", e))?;
            let mut hpc: isize = 0;
            let hr = (api.create)(
                Coord {
                    x: cols as i16,
                    y: rows as i16,
                },
                in_r,
                out_w,
                0,
                &mut hpc,
            );
            let _ = CloseHandle(in_r);
            let _ = CloseHandle(out_w);
            if hr < 0 {
                let _ = CloseHandle(in_w);
                let _ = CloseHandle(out_r);
                return Err(std::io::Error::other(format!(
                    "ConptyCreatePseudoConsole hr={hr:#x}"
                )));
            }

            // QA 04 obs. 1: si falla la lista de atributos hay que cerrar hpc y las tuberías restantes.
            let release = |hpc: isize| {
                (api.close)(hpc);
                let _ = CloseHandle(in_w);
                let _ = CloseHandle(out_r);
            };
            let mut size = 0usize;
            let _ = InitializeProcThreadAttributeList(None, 1, None, &mut size);
            let mut attr_buf = vec![0u8; size];
            let attrs = LPPROC_THREAD_ATTRIBUTE_LIST(attr_buf.as_mut_ptr() as *mut _);
            if let Err(e) = InitializeProcThreadAttributeList(Some(attrs), 1, None, &mut size) {
                release(hpc);
                return Err(werr("InitAttrList", e));
            }
            // PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE = 0x00020016
            if let Err(e) = UpdateProcThreadAttribute(
                attrs,
                0,
                0x0002_0016,
                Some(hpc as *const _),
                std::mem::size_of::<isize>(),
                None,
                None,
            ) {
                DeleteProcThreadAttributeList(attrs);
                release(hpc);
                return Err(werr("UpdateProcThreadAttribute", e));
            }
            let mut si = STARTUPINFOEXW::default();
            si.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
            si.lpAttributeList = attrs;
            // sin esto el hijo hereda std handles inválidos (proceso GUI) y no escribe en la pseudoconsola
            si.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
            let mut wide: Vec<u16> = cmdline.encode_utf16().chain(Some(0)).collect();
            let mut pi = PROCESS_INFORMATION::default();
            let r = CreateProcessW(
                PCWSTR::null(),
                Some(PWSTR(wide.as_mut_ptr())),
                None,
                None,
                false,
                EXTENDED_STARTUPINFO_PRESENT,
                None,
                PCWSTR::null(),
                &si.StartupInfo,
                &mut pi,
            );
            DeleteProcThreadAttributeList(attrs);
            if let Err(e) = r {
                release(hpc);
                return Err(werr("CreateProcessW", e));
            }
            let _ = CloseHandle(pi.hThread);

            let mut reader = std::fs::File::from_raw_handle(out_r.0 as RawHandle);
            let input = std::fs::File::from_raw_handle(in_w.0 as RawHandle);
            let writer = crate::ptywriter::global_queue();
            writer.spawn_writer(input);
            let pty = Arc::new(ConPty {
                api: api.clone(),
                hpc,
                writer,
                process: Mutex::new(Some(pi.hProcess.0 as isize)),
                exit: Mutex::new(None),
                hpc_closed: Once::new(),
            });

            // Vigilante: al terminar el hijo anota el código y cierra la pseudoconsola (sin esto la tubería no da EOF).
            let w = pty.clone();
            let ph = pi.hProcess.0 as isize;
            std::thread::spawn(move || {
                let mut code = 0u32;
                WaitForSingleObject(HANDLE(ph as *mut _), INFINITE);
                let _ = GetExitCodeProcess(HANDLE(ph as *mut _), &mut code);
                *w.exit.lock_ok() = Some(code as i64);
                let mut g = w.process.lock_ok();
                *g = None;
                let _ = CloseHandle(HANDLE(ph as *mut _));
                drop(g);
                w.writer.close();
                w.close_hpc();
            });
            // Lector: solo sostiene Weak-like acceso al código de salida mediante el Arc (se suelta al terminar).
            let r = pty.clone();
            std::thread::spawn(move || {
                let mut buf = vec![0u8; 64 * 1024];
                loop {
                    match reader.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => on_data(&buf[..n]),
                    }
                }
                // el vigilante puede ir un instante por detrás del EOF
                for _ in 0..200 {
                    if r.exit.lock_ok().is_some() {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                let code = r.exit.lock_ok().unwrap_or(-1);
                on_exit(code);
            });
            Ok(pty)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::validate_cwd;

    #[test]
    fn cwd_se_valida_antes_de_abrir() {
        assert!(validate_cwd("Ubuntu", "").is_ok());
        assert!(validate_cwd("Ubuntu", "/tmp").is_ok());
        assert!(validate_cwd("Ubuntu", "/mnt/c/Windows").is_ok());
        assert_eq!(
            validate_cwd("Ubuntu", "/mnt/c/no-existe-agm")
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::NotFound
        );
        assert_eq!(
            validate_cwd("Ubuntu", "/no/existe/agm").unwrap_err().kind(),
            std::io::ErrorKind::NotFound
        );
    }
}
