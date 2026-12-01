//! Sondeo de apertura (story 94, FR-71, S251): UNA invocación de `wsl.exe` que comprueba el directorio y lista las
//! sesiones tmux vivas. La ruta, el socket y el formato viajan como argumentos posicionales del guion (`$2`, `$1`,
//! `$3`), nunca interpolados en él: ningún carácter de la ruta se interpreta como shell. El guion es fijo.
//!
//! [`WslRun`] abstrae la ejecución para poder probar con un doble (retardo, contador de invocaciones, fallo).

use crate::model::{parse_live, LiveSession, LIVE_FORMAT};
use std::io::{self, Read};
use std::process::{Output, Stdio};
use std::time::{Duration, Instant};

/// Tiempo máximo de un sondeo (S203).
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(10);

/// Ruta que se pasa al guion cuando no hay directorio Linux que comprobar (carpeta de Windows): `/` siempre existe.
const NO_DIR: &str = "/";

/// Guion fijo (`sh -c`): `$1` = socket tmux, `$2` = ruta, `$3` = formato. Primera línea `DIR ok|no`; después
/// `tmux list-sessions -F`. `exit 0` final: sin servidor tmux `list-sessions` falla y eso no es un error del sondeo.
const SCRIPT: &str = r#"if [ -d "$2" ]; then echo "DIR ok"; else echo "DIR no"; fi; tmux -L "$1" list-sessions -F "$3" 2>/dev/null; exit 0"#;

/// Ejecuta `wsl.exe -d <distro> --exec <argv…>` con un tiempo límite.
pub trait WslRun: Send + Sync {
    fn run(&self, argv: &[String], timeout: Duration) -> io::Result<Output>;

    /// Como [`run`](Self::run) pero escribe `input` en la entrada estándar del proceso (story 110: el binario del
    /// helper viaja por stdin). Por defecto no está soportado (los dobles de solo sondeo no lo necesitan).
    fn run_input(&self, _argv: &[String], _input: &[u8], _timeout: Duration) -> io::Result<Output> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "run_input no soportado",
        ))
    }
}

/// Ejecutor real: `wsl.exe` con `CREATE_NO_WINDOW`; al vencer el plazo mata el proceso.
pub struct RealWsl {
    pub distro: String,
}

impl WslRun for RealWsl {
    fn run(&self, argv: &[String], timeout: Duration) -> io::Result<Output> {
        self.run_with(argv, None, timeout)
    }
    fn run_input(&self, argv: &[String], input: &[u8], timeout: Duration) -> io::Result<Output> {
        self.run_with(argv, Some(input), timeout)
    }
}

impl RealWsl {
    fn run_with(
        &self,
        argv: &[String],
        input: Option<&[u8]>,
        timeout: Duration,
    ) -> io::Result<Output> {
        let a: Vec<&str> = argv.iter().map(String::as_str).collect();
        let mut child = crate::wsl::exec_command(&self.distro, &a)
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        // La entrada se escribe en un hilo (la tubería puede llenarse); al terminar se cierra y el proceso ve EOF.
        let writer = input.and_then(|data| {
            let mut stdin = child.stdin.take()?;
            let data = data.to_vec();
            Some(std::thread::spawn(move || {
                use std::io::Write;
                let _ = stdin.write_all(&data);
            }))
        });
        let drain = |mut r: Box<dyn Read + Send>| {
            std::thread::spawn(move || {
                let mut v = Vec::new();
                let _ = r.read_to_end(&mut v);
                v
            })
        };
        let out = child.stdout.take().map(|s| drain(Box::new(s)));
        let err = child.stderr.take().map(|s| drain(Box::new(s)));
        let t0 = Instant::now();
        let status = loop {
            if let Some(s) = child.try_wait()? {
                break s;
            }
            if t0.elapsed() >= timeout {
                let _ = child.kill();
                let _ = child.wait();
                if let Some(w) = writer {
                    let _ = w.join();
                }
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    format!("WSL no respondió en {} s", timeout.as_secs()),
                ));
            }
            std::thread::sleep(Duration::from_millis(15));
        };
        if let Some(w) = writer {
            let _ = w.join();
        }
        let join = |h: Option<std::thread::JoinHandle<Vec<u8>>>| {
            h.and_then(|h| h.join().ok()).unwrap_or_default()
        };
        Ok(Output {
            status,
            stdout: join(out),
            stderr: join(err),
        })
    }
}

/// Resultado de un sondeo de apertura.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenProbe {
    /// El directorio existe en la distro (siempre `true` si no se pidió comprobar ninguno).
    pub dir_ok: bool,
    /// Sesiones tmux vivas del socket (vacío si no hay servidor).
    pub live: Vec<LiveSession>,
}

/// Argumentos tras `--exec` del sondeo. `path = None`: solo sesiones (carpeta de Windows, ya comprobada en local).
pub fn probe_argv(socket: &str, path: Option<&str>) -> Vec<String> {
    [
        "sh",
        "-c",
        SCRIPT,
        "sh",
        socket,
        path.unwrap_or(NO_DIR),
        LIVE_FORMAT,
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

/// Interpreta la salida del guion: `DIR ok|no` y luego las sesiones. `None` si falta la línea `DIR` (la distro no
/// existe, `wsl.exe` falló, salida basura).
pub fn parse_probe(stdout: &str) -> Option<OpenProbe> {
    let (first, rest) = stdout.split_once('\n').unwrap_or((stdout, ""));
    let dir_ok = match first.trim_end_matches('\r') {
        "DIR ok" => true,
        "DIR no" => false,
        _ => return None,
    };
    Some(OpenProbe {
        dir_ok,
        live: parse_live(rest),
    })
}

/// UNA invocación de `wsl.exe` por apertura (FR-71 AC4). Error = mensaje para el usuario (timeout, WSL caído, distro
/// inexistente).
pub fn open_probe(
    runner: &dyn WslRun,
    distro: &str,
    socket: &str,
    path: Option<&str>,
) -> Result<OpenProbe, String> {
    let o = runner
        .run(&probe_argv(socket, path), PROBE_TIMEOUT)
        .map_err(|e| match e.kind() {
            io::ErrorKind::TimedOut => format!("WSL ({distro}) no respondió a tiempo"),
            _ => format!("no se pudo ejecutar WSL ({distro}): {e}"),
        })?;
    parse_probe(&String::from_utf8_lossy(&o.stdout)).ok_or_else(|| {
        format!("WSL ({distro}) no respondió como se esperaba; ¿existe la distribución?")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    #[cfg(unix)]
    fn out(stdout: &str) -> Output {
        use std::os::unix::process::ExitStatusExt;
        Output {
            status: std::process::ExitStatus::from_raw(0),
            stdout: stdout.as_bytes().to_vec(),
            stderr: vec![],
        }
    }
    #[cfg(windows)]
    fn out(stdout: &str) -> Output {
        use std::os::windows::process::ExitStatusExt;
        Output {
            status: std::process::ExitStatus::from_raw(0),
            stdout: stdout.as_bytes().to_vec(),
            stderr: vec![],
        }
    }

    /// Doble: retardo, respuesta fija y registro de invocaciones.
    struct Fake {
        delay: Duration,
        reply: io::Result<String>,
        calls: AtomicUsize,
        argv: Mutex<Vec<Vec<String>>>,
    }
    impl Fake {
        fn new(reply: io::Result<String>) -> Self {
            Fake {
                delay: Duration::ZERO,
                reply,
                calls: AtomicUsize::new(0),
                argv: Mutex::new(vec![]),
            }
        }
    }
    impl WslRun for Fake {
        fn run(&self, argv: &[String], _t: Duration) -> io::Result<Output> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.argv.lock().unwrap().push(argv.to_vec());
            std::thread::sleep(self.delay);
            match &self.reply {
                Ok(s) => Ok(out(s)),
                Err(e) => Err(io::Error::new(e.kind(), e.to_string())),
            }
        }
    }

    #[test]
    fn una_sola_invocacion_por_apertura() {
        let f = Fake::new(Ok("DIR ok\np-1|/home/u/p|/home/u/p\n".into()));
        let r = open_probe(&f, "Ubuntu", "agm", Some("/home/u/p")).unwrap();
        assert_eq!(f.calls.load(Ordering::SeqCst), 1);
        assert!(r.dir_ok);
        assert_eq!(r.live.len(), 1);
        assert_eq!(r.live[0].name, "p-1");
    }

    #[test]
    fn directorio_inexistente_y_sin_servidor_tmux() {
        let f = Fake::new(Ok("DIR no\r\n".into()));
        let r = open_probe(&f, "Ubuntu", "agm", Some("/no/existe")).unwrap();
        assert!(!r.dir_ok);
        assert!(r.live.is_empty());
    }

    #[test]
    fn salida_basura_o_distro_inexistente_es_error() {
        let f = Fake::new(Ok("There is no distribution with the supplied name.".into()));
        assert!(open_probe(&f, "Nada", "agm", Some("/x")).is_err());
        assert!(parse_probe("").is_none());
    }

    #[test]
    fn timeout_y_fallo_de_ejecucion_son_error_legible() {
        let f = Fake::new(Err(io::Error::new(io::ErrorKind::TimedOut, "t")));
        let e = open_probe(&f, "Ubuntu", "agm", Some("/x")).unwrap_err();
        assert!(e.contains("no respondió"), "{e}");
        let f = Fake::new(Err(io::Error::new(io::ErrorKind::NotFound, "sin wsl")));
        assert!(open_probe(&f, "Ubuntu", "agm", None)
            .unwrap_err()
            .contains("no se pudo ejecutar"));
    }

    #[test]
    fn ruta_y_socket_van_como_argumentos_posicionales_nunca_en_el_guion() {
        for p in [
            "/tmp/a b",
            "/tmp/x;touch /tmp/pwn",
            "/tmp/$(id)",
            "/tmp/`id`",
            "/tmp/q\"uo'te",
            "/tmp/salto\nlinea",
            "/tmp/ñandú 日本",
            "-guion",
        ] {
            let a = probe_argv("sock;x", Some(p));
            assert_eq!(a.len(), 7);
            assert_eq!(&a[..4], ["sh", "-c", SCRIPT, "sh"]);
            assert_eq!(a[4], "sock;x");
            assert_eq!(a[5], p);
            assert!(!a[2].contains(p) && !a[2].contains("sock;x"));
        }
        assert_eq!(probe_argv("s", None)[5], "/");
    }

    #[test]
    fn el_doble_con_retardo_no_bloquea_a_quien_lo_lanza_en_otro_hilo() {
        let mut f = Fake::new(Ok("DIR ok\n".into()));
        f.delay = Duration::from_millis(150);
        let f = std::sync::Arc::new(f);
        let f2 = f.clone();
        let t0 = Instant::now();
        let h = std::thread::spawn(move || open_probe(&*f2, "U", "s", Some("/x")));
        assert!(t0.elapsed() < Duration::from_millis(100));
        assert!(h.join().unwrap().is_ok());
        assert_eq!(f.calls.load(Ordering::SeqCst), 1);
    }
}
