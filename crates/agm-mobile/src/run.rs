//! El servidor de ADB puede heredar las tuberías. Leer solo los bytes disponibles
//! hasta la salida del proceso propio evita esperar EOF o abandonar hilos lectores.
use std::io::{self, PipeReader, Read};
use std::process::{Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

const CAP: usize = 64 * 1024;

#[cfg(windows)]
pub(super) fn available(pipe: &PipeReader) -> io::Result<usize> {
    use std::{os::windows::io::AsRawHandle, ptr::null_mut};
    use windows_sys::Win32::System::Pipes::PeekNamedPipe;
    let mut n = 0;
    // SAFETY: el handle vive durante la llamada. Solo solicitamos el recuento.
    if unsafe {
        PeekNamedPipe(
            pipe.as_raw_handle(),
            null_mut(),
            0,
            null_mut(),
            &mut n,
            null_mut(),
        )
    } == 0
    {
        let e = io::Error::last_os_error();
        if e.kind() != io::ErrorKind::BrokenPipe {
            return Err(e);
        }
    }
    Ok(n as usize)
}

#[cfg(unix)]
pub(super) fn available(pipe: &PipeReader) -> io::Result<usize> {
    use std::os::fd::AsRawFd;
    let mut n: libc::c_int = 0;
    // SAFETY: descriptor abierto y puntero al entero que espera FIONREAD.
    if unsafe { libc::ioctl(pipe.as_raw_fd(), libc::FIONREAD, &mut n) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(n as usize)
}

fn drain(pipe: &mut PipeReader, bytes: &mut Vec<u8>) -> io::Result<usize> {
    let n = available(pipe)?;
    let old = bytes.len();
    if n > CAP - old {
        return Err(io::Error::other("Salida truncada (límite de 64 KiB)"));
    }
    bytes.resize(old + n, 0);
    pipe.read_exact(&mut bytes[old..])?;
    Ok(n)
}

pub(super) fn capture(cmd: Command) -> Result<String, String> {
    run(cmd, Duration::from_secs(5)).map_err(|e| e.to_string())
}

pub(super) fn process(
    mut cmd: Command,
    timeout: Option<Duration>,
    mut read: impl FnMut(&mut PipeReader, &mut PipeReader) -> io::Result<usize>,
) -> io::Result<ExitStatus> {
    let (mut out, stdout) = io::pipe()?;
    let (mut err, stderr) = io::pipe()?;
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(stdout)
        .stderr(stderr)
        .spawn()?;
    drop(cmd);
    let start = Instant::now();
    // Las compilaciones pueden pasar minutos sin escribir. Tras cada ráfaga
    // volvemos a una espera corta. Las consultas breves conservan sus 3 ms.
    const MIN_WAIT: Duration = Duration::from_millis(3);
    let mut wait = MIN_WAIT;
    loop {
        let result = child.try_wait().and_then(|status| {
            let n = read(&mut out, &mut err)?;
            Ok((status, n))
        });
        let failure = match result {
            Ok((Some(status), _)) => return Ok(status),
            Ok(_) if timeout.is_some_and(|limit| start.elapsed() >= limit) => {
                io::Error::other("Tiempo de espera agotado")
            }
            Ok((None, n)) => {
                if n == 0 {
                    std::thread::sleep(wait);
                    if timeout.is_none() {
                        wait = (wait * 2).min(Duration::from_millis(32));
                    }
                } else {
                    wait = MIN_WAIT;
                }
                continue;
            }
            Err(e) => e,
        };
        let _ = child.kill();
        child.wait()?;
        return Err(failure);
    }
}

pub(crate) fn run(cmd: Command, timeout: Duration) -> io::Result<String> {
    run_until(cmd, timeout, &std::sync::atomic::AtomicBool::new(false))
}

pub(crate) fn run_until(
    cmd: Command,
    timeout: Duration,
    stop: &std::sync::atomic::AtomicBool,
) -> io::Result<String> {
    let check = || {
        if stop.load(std::sync::atomic::Ordering::Acquire) {
            Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "Operación detenida. Verifica el estado antes de reintentar",
            ))
        } else {
            Ok(())
        }
    };
    check()?;
    let (mut text, mut diagnostic) = (Vec::new(), Vec::new());
    let status = process(cmd, Some(timeout), |out, err| {
        check()?;
        Ok(drain(out, &mut text)? + drain(err, &mut diagnostic)?)
    })?;
    if !status.success() || (text.is_empty() && !diagnostic.is_empty()) {
        let bytes = if diagnostic.is_empty() {
            &text
        } else {
            &diagnostic
        };
        let detail: String = String::from_utf8_lossy(bytes)
            .trim()
            .chars()
            .take(512)
            .collect();
        return Err(io::Error::other(format!("{status} · {detail}")));
    }
    String::from_utf8(text).map_err(|_| io::Error::other("Salida ilegible (UTF-8)"))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use agm_git::proc::command;

    fn shell(line: &str) -> Command {
        let mut cmd = command("/bin/sh");
        cmd.args(["-c", line]);
        cmd
    }

    #[test]
    fn bounds_both_streams_and_rejects_corruption() {
        for script in ["head -c 70000 /dev/zero", "head -c 70000 /dev/zero >&2"] {
            assert!(capture(shell(script)).unwrap_err().contains("truncada"));
        }
        assert!(capture(shell("printf '\\377'"))
            .unwrap_err()
            .contains("ilegible"));
        assert!(capture(shell("echo error >&2")).is_err());
        assert_eq!(
            capture(shell("head -c 64000 /dev/zero >&2; printf ok")).unwrap(),
            "ok"
        );
    }

    #[test]
    fn timeout_and_inherited_pipe_do_not_block() {
        let start = Instant::now();
        assert!(run(shell("exec sleep 4"), Duration::from_millis(60))
            .unwrap_err()
            .to_string()
            .contains("agotado"));
        assert_eq!(capture(shell("sleep 2 & printf ready")).unwrap(), "ready");
        assert!(start.elapsed() < Duration::from_secs(1));
    }
}
