//! Constructor único de `Command` de la app (FR-32, S65, architecture §9.4).
//! En Windows añade `CREATE_NO_WINDOW`: sin él, cada `wsl.exe`/`git.exe`/`taskkill.exe` lanzado desde un proceso GUI
//! abre (y parpadea) una ventana de consola. Todo `Command::new` de código de producción debe pasar por aquí; lo vigila
//! `agm-core/tests/no_console_window.rs`. ConPTY (`CreateProcessW`) no usa `Command` y no se toca.
use std::ffi::OsStr;
use std::process::Command;

/// `CREATE_NO_WINDOW` de `CreateProcess`.
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// `Command::new(program)` que en Windows no abre ventana de consola.
pub fn command(program: impl AsRef<OsStr>) -> Command {
    #[allow(unused_mut)]
    let mut c = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    c
}

#[cfg(all(test, unix))]
mod tests {
    #[test]
    fn command_ejecuta() {
        let o = super::command("echo").arg("hola").output().unwrap();
        assert_eq!(String::from_utf8_lossy(&o.stdout).trim(), "hola");
    }
}
