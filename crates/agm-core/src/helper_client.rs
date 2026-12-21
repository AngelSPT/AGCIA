//! Cliente del helper (protocolo v1): handshake `Hello`, `ListTree` y `Watch`.
//! Genérico sobre Read/Write; `spawn_wsl` lo lanza con `wsl.exe -d <distro> -- bash -c 'exec ~/.local/bin/agm-helper --stdio'`.
use agm_proto::*;
use std::io::{self, BufReader, Read, Write};
use std::process::{Child, Stdio};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

/// Tiempo máximo para recibir el `HelloOk` (story 90): un WSL colgado no retiene al llamante más que esto.
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);

/// Comando que ejecuta bash dentro de WSL (la tilde la expande bash, sin comillas que escapar).
pub const WSL_HELPER_CMD: &str = "exec ~/.local/bin/agm-helper --stdio";

#[derive(Debug)]
pub enum HelperError {
    Io(io::Error),
    /// El helper habla otro protocolo: la app avisa e ignora el helper.
    ProtoMismatch {
        app: u32,
        helper: u32,
        helper_version: String,
    },
    /// El helper cerró antes del `HelloOk` o respondió otra cosa.
    NoHello,
    /// El helper no contestó al `Hello` dentro del tope (story 90); el proceso se mata.
    HelloTimeout(Duration),
    /// Otro hilo hacía la misma conexión y falló (se comparte su mensaje); story 90.
    Shared(String),
}
impl std::fmt::Display for HelperError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HelperError::Io(e) => write!(f, "E/S del helper: {e}"),
            HelperError::ProtoMismatch { app, helper, helper_version } => {
                write!(f, "helper {helper_version} habla protocolo {helper}, la app {app}: helper ignorado (reinstálalo con scripts/install-helper.sh)")
            }
            HelperError::Shared(m) => write!(f, "{m}"),
            HelperError::HelloTimeout(d) => write!(f, "el helper no respondió al Hello en {} s (sin conexión; se reintentará)", d.as_secs_f32()),
            HelperError::NoHello => write!(f, "el helper no respondió al Hello (¿falta o es antiguo? instálalo con scripts/install-helper.sh)"),
        }
    }
}
impl std::error::Error for HelperError {}
impl From<io::Error> for HelperError {
    fn from(e: io::Error) -> Self {
        HelperError::Io(e)
    }
}

pub struct HelperClient<W: Write> {
    w: W,
    pub helper_version: String,
    /// Capacidades declaradas en el `HelloOk` (vacío en helpers anteriores a la story 14).
    pub features: Vec<String>,
    next_id: u32,
    /// Mensajes del helper (TreeBatch/TreeDone/FsEvent/Error); los tipos desconocidos ya están descartados.
    pub rx: Receiver<Msg>,
    child: Option<Child>,
    /// Carpeta de runtime propia de `spawn_isolated` (se borra al soltar el cliente).
    iso_dir: Option<std::path::PathBuf>,
}

impl<W: Write> HelperClient<W> {
    /// Handshake con tope [`HANDSHAKE_TIMEOUT`] y luego un hilo lector que alimenta `rx`.
    pub fn connect<R: Read + Send + 'static>(r: R, w: W, app: &str) -> Result<Self, HelperError> {
        Self::connect_timeout(r, w, app, HANDSHAKE_TIMEOUT)
    }

    /// Como [`connect`](Self::connect) con tope explícito. La lectura va en un hilo propio (la lectura de una tubería no
    /// admite timeout): si vence, devuelve `HelloTimeout` y el hilo termina solo cuando el llamante cierra/mata el proceso
    /// (en `spawn_with` se mata al volver con error, lo que da EOF al hilo).
    pub fn connect_timeout<R: Read + Send + 'static>(
        r: R,
        mut w: W,
        app: &str,
        timeout: Duration,
    ) -> Result<Self, HelperError> {
        let mut r = BufReader::new(r);
        Frame::json(
            HELLO,
            0,
            &Hello {
                proto: PROTO_VERSION,
                app: app.into(),
            },
        )
        .write_to(&mut w)?;
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            while let Ok(Some(f)) = Frame::read_from(&mut r) {
                match Msg::from_frame(&f) {
                    Msg::Unknown { .. } => {}
                    m => {
                        if tx.send(m).is_err() {
                            break;
                        }
                    }
                }
            }
        });
        let end = Instant::now() + timeout;
        let ok = loop {
            match rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
                Ok(Msg::HelloOk(ok)) => break ok,
                Ok(_) => continue, // basura previa al HelloOk: se descarta
                Err(RecvTimeoutError::Timeout) => return Err(HelperError::HelloTimeout(timeout)),
                Err(RecvTimeoutError::Disconnected) => return Err(HelperError::NoHello),
            }
        };
        if ok.proto != PROTO_VERSION {
            return Err(HelperError::ProtoMismatch {
                app: PROTO_VERSION,
                helper: ok.proto,
                helper_version: ok.helper_version,
            });
        }
        Ok(Self {
            w,
            helper_version: ok.helper_version,
            features: ok.features,
            next_id: 1,
            rx,
            child: None,
            iso_dir: None,
        })
    }

    /// Mata el proceso del helper (si lo lanzó este cliente); idempotente.
    pub fn shutdown(&mut self) {
        if let Some(c) = self.child.as_mut() {
            let _ = c.kill();
            let _ = c.wait();
        }
        if let Some(d) = self.iso_dir.take() {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    fn id(&mut self) -> u32 {
        self.next_id += 1;
        self.next_id - 1
    }
    /// Pide el árbol; devuelve el id de la petición (llegan TreeBatch/TreeDone con ese id).
    pub fn list_tree(&mut self, path: &str, hidden: bool) -> io::Result<u32> {
        self.list_tree_depth(path, hidden, None)
    }
    /// Como `list_tree` con `max_depth` (story 88, FR-72: `Some(1)` = solo los hijos directos). Sin la feature
    /// `tree_depth` el campo NO se envía (un helper antiguo devolvería el árbol entero): se pide sin límite.
    pub fn list_tree_depth(
        &mut self,
        path: &str,
        hidden: bool,
        max_depth: Option<u32>,
    ) -> io::Result<u32> {
        self.list_tree_opts(path, hidden, max_depth, false)
    }
    /// Como `list_tree_depth` con `show_ignored` (story 113, FR-89 a: lista también lo ignorado y lo marca). Sin la feature
    /// `tree_ignored` el campo NO se envía (el helper antiguo lo ignoraría y devolvería el listado sin ignorados):
    /// el llamante decide si degrada con [`HelperClient::has_tree_ignored`].
    pub fn list_tree_opts(
        &mut self,
        path: &str,
        hidden: bool,
        max_depth: Option<u32>,
        show_ignored: bool,
    ) -> io::Result<u32> {
        let id = self.id();
        let max_depth = max_depth.filter(|_| self.has_tree_depth());
        let show_ignored = (show_ignored && self.has_tree_ignored()).then_some(true);
        Frame::json(
            LIST_TREE,
            id,
            &ListTreeReq {
                path: path.into(),
                hidden,
                batch: 4000,
                max_depth,
                show_ignored,
            },
        )
        .write_to(&mut self.w)?;
        Ok(id)
    }
    pub fn has_tree_ignored(&self) -> bool {
        self.features.iter().any(|f| f == FEATURE_TREE_IGNORED)
    }
    pub fn has_tree_depth(&self) -> bool {
        self.features.iter().any(|f| f == FEATURE_TREE_DEPTH)
    }
    /// Suscribe cambios; devuelve el id de la suscripción.
    pub fn watch(&mut self, path: &str) -> io::Result<u32> {
        self.watch_opts(path, false)
    }
    /// Como `watch`; con `show_ignored` (story 113) y la feature `tree_ignored`, los eventos de entradas ignoradas no se descartan.
    pub fn watch_opts(&mut self, path: &str, show_ignored: bool) -> io::Result<u32> {
        let id = self.id();
        let show_ignored = (show_ignored && self.has_tree_ignored()).then_some(true);
        Frame::json(
            WATCH,
            id,
            &WatchReq {
                path: path.into(),
                show_ignored,
            },
        )
        .write_to(&mut self.w)?;
        Ok(id)
    }
    /// Pide hasta `max` bytes de un fichero (story 14); llega un `FileData` o un `Error` con ese id.
    pub fn read_file(&mut self, path: &str, max: u64) -> io::Result<u32> {
        let id = self.id();
        Frame::json(
            READ_FILE,
            id,
            &ReadFileReq {
                path: path.into(),
                max,
            },
        )
        .write_to(&mut self.w)?;
        Ok(id)
    }
    /// Pide escribir `data` en `path` de forma atómica (story 33); llega un `WriteOk` o un `Error` (`conflict`, `perm`, `io`)
    /// con ese id. Sin la feature `write_file` no se emite nada (`Err(Unsupported)`): degradación con aviso, nunca bloqueo.
    pub fn write_file(
        &mut self,
        path: &str,
        expect_sha256: Option<&str>,
        create: bool,
        data: &[u8],
    ) -> io::Result<u32> {
        if !self.features.iter().any(|f| f == FEATURE_WRITE_FILE) {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "el helper no declara «write_file»",
            ));
        }
        if data.len() + path.len() + 512 > MAX_PAYLOAD {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "contenido demasiado grande para una trama",
            ));
        }
        let id = self.id();
        let req = WriteFileReq {
            path: path.into(),
            expect_sha256: expect_sha256.map(Into::into),
            create,
            eol_agnostic: true,
        };
        Frame::new(WRITE_FILE, id, encode_write_file(&req, data)).write_to(&mut self.w)?;
        Ok(id)
    }
    /// ¿El helper es el receptor de hooks (story 26)? Sin la feature no se emite `HookDecision` (degradación sin bloqueo).
    pub fn has_hooks(&self) -> bool {
        self.features.iter().any(|f| f == FEATURE_HOOKS)
    }
    /// Otro helper ya recibe los hooks de este socket (S34): la app lo avisa.
    pub fn hooks_busy(&self) -> bool {
        self.features.iter().any(|f| f == FEATURE_HOOKS_BUSY)
    }
    /// Responde a un `PermissionRequest` pendiente (`seq` = el del `HookEvent`). No hace nada sin la feature `hooks`.
    pub fn hook_decide(
        &mut self,
        seq: u64,
        decision: Decision,
        reason: Option<&str>,
    ) -> io::Result<bool> {
        if !self.has_hooks() {
            return Ok(false);
        }
        Frame::json(
            HOOK_DECISION,
            0,
            &HookDecision {
                seq,
                decision,
                reason: reason.map(Into::into),
            },
        )
        .write_to(&mut self.w)?;
        Ok(true)
    }
    /// Pide el estado de git de `root` (story 27); llega un `GitInfo` o un `Error` (`norepo`, `timeout`…) con ese id.
    /// Sin la feature `git` no se emite nada (`Err(Unsupported)`): degradación sin bloqueo.
    pub fn git_status(&mut self, root: &str) -> io::Result<u32> {
        if !self.features.iter().any(|f| f == FEATURE_GIT) {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "el helper no declara «git»",
            ));
        }
        let id = self.id();
        Frame::json(GIT_STATUS, id, &GitStatusReq { root: root.into() }).write_to(&mut self.w)?;
        Ok(id)
    }
    /// Pide `claude agents --json` (story 27); llega `AgentsData` o `Error`. Sin la feature `agents` no se emite.
    pub fn agents_list(&mut self) -> io::Result<u32> {
        if !self.features.iter().any(|f| f == FEATURE_AGENTS) {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "el helper no declara «agents»",
            ));
        }
        let id = self.id();
        Frame::new(AGENTS_LIST, id, vec![]).write_to(&mut self.w)?;
        Ok(id)
    }
    /// Operación de archivo (story 46): llegan `FsResult` de progreso y uno final (`done`) con ese id, o un `Error`.
    /// Sin la feature `fsops` no se emite NINGUNA trama (`Err(Unsupported)`): el cliente informa «reinstala el helper».
    pub fn fs_op(&mut self, req: &FsOpReq) -> io::Result<u32> {
        if !self.has_fsops() {
            return Err(io::Error::new(io::ErrorKind::Unsupported, "el helper instalado no soporta operaciones de archivo («fsops»): reinstálalo con scripts/install-helper.sh"));
        }
        let id = self.id();
        Frame::json(FS_OP, id, req).write_to(&mut self.w)?;
        Ok(id)
    }
    /// Cancela la operación `id` (sin respuesta propia: la operación termina con `cancelled`).
    pub fn fs_cancel(&mut self, id: u32) -> io::Result<()> {
        if !self.has_fsops() {
            return Ok(());
        }
        let n = self.id();
        Frame::json(FS_CANCEL, n, &FsCancel { id }).write_to(&mut self.w)
    }
    /// Métricas de uso de IA (story 63): llegan `UsageProgress` (si hay que indexar) y un `UsageData` final con ese id, o
    /// un `Error` (`cancelled`). Sin la feature `usage` no se emite NINGUNA trama: el cliente informa «reinstala el helper».
    pub fn usage(&mut self, req: &UsageReq) -> io::Result<u32> {
        if !self.has_usage() {
            return Err(io::Error::new(io::ErrorKind::Unsupported, "el helper instalado no soporta el panel de uso («usage»): reinstálalo con scripts/install-helper.sh"));
        }
        let id = self.id();
        Frame::json(USAGE_REQ, id, req).write_to(&mut self.w)?;
        Ok(id)
    }
    /// Cancela la petición de uso `id` (termina con `Error` `cancelled`). Sin la feature no emite nada.
    pub fn usage_cancel(&mut self, id: u32) -> io::Result<()> {
        if !self.has_usage() {
            return Ok(());
        }
        let n = self.id();
        Frame::json(USAGE_CANCEL, n, &UsageCancel { id }).write_to(&mut self.w)
    }
    pub fn has_usage(&self) -> bool {
        self.features.iter().any(|f| f == FEATURE_USAGE)
    }
    /// Story 71 (FR-54): orden de scrollback de tmux; llega un `TmuxState` o un `Error` con ese id. Sin la feature `tmux` no
    /// se emite NINGUNA trama (`Err(Unsupported)`): la app usa el modo degradado por `wsl.exe`.
    pub fn tmux(&mut self, req: &TmuxReq) -> io::Result<u32> {
        if !self.has_tmux() {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "el helper no declara «tmux»",
            ));
        }
        let id = self.id();
        Frame::json(TMUX_REQ, id, req).write_to(&mut self.w)?;
        Ok(id)
    }
    /// Story 81 (v1.5, FR-65): existencia/tipo de hasta 64 rutas POSIX absolutas; llega un `StatData` o un `Error` con ese id.
    /// Sin la feature `stat` no se emite NINGUNA trama (`Err(Unsupported)`): la app usa el respaldo con `READ_FILE{max: 0}`.
    pub fn stat(&mut self, paths: &[String]) -> io::Result<u32> {
        if !self.has_stat() {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "el helper no declara «stat»",
            ));
        }
        if paths.len() > STAT_MAX_PATHS {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "demasiadas rutas para un STAT_REQ",
            ));
        }
        let id = self.id();
        Frame::json(
            STAT_REQ,
            id,
            &StatReq {
                paths: paths.to_vec(),
            },
        )
        .write_to(&mut self.w)?;
        Ok(id)
    }
    /// Story 151 (v1.9, FR-104, S325): consulta de transcripts (`ctx`/`history`); llega un `TranscriptData` o un `Error` con ese id.
    /// Sin la feature `transcripts` no se emite NINGUNA trama (`Err(Unsupported)`): la app degrada a «n/d» y no reintenta.
    pub fn transcripts(&mut self, req: &TranscriptReq) -> io::Result<u32> {
        if !self.has_transcripts() {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "el helper no declara «transcripts»",
            ));
        }
        let id = self.id();
        Frame::json(TRANSCRIPT_REQ, id, req).write_to(&mut self.w)?;
        Ok(id)
    }
    /// Story 153 (FR-105, S327): pide la lista de sesiones de `cwd` (`op:"history"`); `count` = ids cuyos mensajes se cuentan
    /// (se descartan los ids no válidos antes de enviar). Con un helper sin `transcripts` no se envía nada y el error es el
    /// texto [`crate::history::HELPER_OUTDATED`] (no fatal: la UI lo muestra y no reintenta).
    pub fn history(&mut self, cwd: &str, limit: u32, count: &[String]) -> Result<u32, String> {
        let req = crate::history::request(cwd, limit, count);
        self.transcripts(&req).map_err(|e| {
            if e.kind() == io::ErrorKind::Unsupported {
                crate::history::HELPER_OUTDATED.to_string()
            } else {
                e.to_string()
            }
        })
    }
    /// Story 159 (v1.9, FR-109, S334): captura el scrollback de `req.session` y busca `req.query`; llega un `CaptureData` o un
    /// `Error` (`busy`, `cancelled`, `timeout`, `notmux`, `failed`) con ese id. Sin la feature `capture` no se emite NINGUNA
    /// trama (`Err(Unsupported)`): la app muestra «actualiza el helper» (no hay modo degradado por `wsl.exe`).
    pub fn capture(&mut self, req: &CaptureReq) -> io::Result<u32> {
        if !self.has_capture() {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "el helper no declara «capture»",
            ));
        }
        let id = self.id();
        Frame::json(CAPTURE_REQ, id, req).write_to(&mut self.w)?;
        Ok(id)
    }
    pub fn has_capture(&self) -> bool {
        self.features.iter().any(|f| f == FEATURE_CAPTURE)
    }
    /// Solo para diagnóstico. Un helper antiguo nunca recibe la consulta.
    pub(crate) fn request_build(&mut self) -> io::Result<u32> {
        if !self.features.iter().any(|f| f == FEATURE_HELPER_BUILD) {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "helper sin huella",
            ));
        }
        let id = self.id();
        Frame::new(HELPER_BUILD_REQ, id, vec![]).write_to(&mut self.w)?;
        Ok(id)
    }
    pub fn has_transcripts(&self) -> bool {
        self.features.iter().any(|f| f == FEATURE_TRANSCRIPTS)
    }
    pub fn has_stat(&self) -> bool {
        self.features.iter().any(|f| f == FEATURE_STAT)
    }
    pub fn has_tmux(&self) -> bool {
        self.features.iter().any(|f| f == FEATURE_TMUX)
    }
    pub fn has_fsops(&self) -> bool {
        self.features.iter().any(|f| f == FEATURE_FSOPS)
    }
    pub fn has_git_show(&self) -> bool {
        self.features.iter().any(|f| f == FEATURE_GIT_SHOW)
    }
    /// Contenido de `HEAD:<path>` (story 141, FR-98); llega `GitShowData` o `Error`. Sin la feature `git_show` no se emite NINGUNA
    /// trama (`Err(Unsupported)`).
    pub fn git_show(&mut self, root: &str, path: &str) -> io::Result<u32> {
        if !self.has_git_show() {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "el helper no declara «git_show»: reinstálalo con scripts/install-helper.sh",
            ));
        }
        let id = self.id();
        Frame::json(
            GIT_SHOW_REQ,
            id,
            &GitShowReq {
                root: root.into(),
                path: path.into(),
            },
        )
        .write_to(&mut self.w)?;
        Ok(id)
    }
    pub fn has_search(&self) -> bool {
        self.features.iter().any(|f| f == FEATURE_SEARCH)
    }
    /// Búsqueda global (story 137, FR-96): llegan varios `SearchData` (el último con `done`) o un `Error` con ese id. Sin la
    /// feature `search` no se emite NINGUNA trama (`Err(Unsupported)`): el cliente informa «reinstala el helper».
    pub fn search(&mut self, req: &SearchReq) -> io::Result<u32> {
        if !self.has_search() {
            return Err(io::Error::new(io::ErrorKind::Unsupported, "Buscar requiere actualizar el helper («search»): reinstálalo con scripts/install-helper.sh"));
        }
        let id = self.id();
        Frame::json(SEARCH_REQ, id, req).write_to(&mut self.w)?;
        Ok(id)
    }
    /// Cancela la búsqueda `id` (sin respuesta propia: termina con `done` + `cancelled`). Sin la feature no emite nada.
    pub fn search_cancel(&mut self, id: u32) -> io::Result<()> {
        if !self.has_search() {
            return Ok(());
        }
        let n = self.id();
        Frame::json(SEARCH_CANCEL, n, &SearchCancel { id }).write_to(&mut self.w)
    }
    pub fn unwatch(&mut self, id: u32) -> io::Result<()> {
        Frame::new(UNWATCH, id, vec![]).write_to(&mut self.w)
    }
}

impl HelperClient<std::process::ChildStdin> {
    /// Lanza `wsl.exe [-d distro] -- bash -c 'exec ~/.local/bin/agm-helper --stdio'` (A4: un helper
    /// por distro y sesión). Se invoca por ruta: `~/.local/bin` no está en el PATH de un
    /// `wsl.exe --` no interactivo (con `agm-helper` a secas falla con `execvpe`).
    pub fn spawn_wsl(distro: Option<&str>, app: &str) -> Result<Self, HelperError> {
        let mut args: Vec<&str> = vec![];
        if let Some(d) = distro {
            args.extend(["-d", d]);
        }
        // `--exec`: sin shell intermedio; la cadena es fija (sin datos de usuario)
        // Verificación (story 34): `AGM_HELPER_BIN=/ruta/agm-helper` (ruta absoluta de WSL) lanza OTRO helper (p. ej. el
        // compilado del worktree) AISLADO: `XDG_RUNTIME_DIR` temporal y `AGM_NO_CLAUDE_VERSION=1`, de modo que nunca toca
        // el `hook.sock` real ni el helper instalado del usuario.
        // Solo con `test-hooks` (D4, QA 34): el binario de producción ignora la variable. Una ruta inválida se anota y se
        // IGNORA (cae al helper instalado: se avisa por stderr/log). El directorio temporal se borra al terminar (`trap`).
        #[cfg(feature = "test-hooks")]
        let alt = std::env::var("AGM_HELPER_BIN").ok().and_then(|p| {
            if p.starts_with('/')
                && p.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "/._-".contains(c))
            {
                Some(p)
            } else {
                eprintln!(
                    "AGM_HELPER_BIN descartada (ruta no válida): {p:?}; se usa el helper instalado"
                );
                None
            }
        });
        #[cfg(not(feature = "test-hooks"))]
        let alt: Option<String> = None;
        let cmd = match &alt {
            Some(p) => format!("d=$(mktemp -d /tmp/agm-iso-XXXXXX); trap 'rm -rf \"$d\"' EXIT; XDG_RUNTIME_DIR=$d AGM_NO_CLAUDE_VERSION=1 {p} --stdio"),
            None => WSL_HELPER_CMD.to_string(),
        };
        args.extend(["--exec", "bash", "-c", &cmd]);
        Self::spawn_with("wsl.exe", &args, app)
    }
    /// Lanza `<bin> --stdio` AISLADO: `XDG_RUNTIME_DIR` propio (carpeta temporal) y `AGM_NO_CLAUDE_VERSION=1`, de modo que
    /// nunca toma el `hook.sock` real del usuario. Obligatorio en tests, ejemplos y benches (S26-D1; lo vigila un test).
    pub fn spawn_isolated(bin: &str, app: &str) -> Result<Self, HelperError> {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "agm-iso-{}-{}",
            std::process::id(),
            N.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&dir)?;
        let xdg = format!("XDG_RUNTIME_DIR={}", dir.display());
        match Self::spawn_with(
            "env",
            &[&xdg, "AGM_NO_CLAUDE_VERSION=1", bin, "--stdio"],
            app,
        ) {
            Ok(mut c) => {
                c.iso_dir = Some(dir);
                Ok(c)
            }
            Err(e) => {
                let _ = std::fs::remove_dir_all(&dir);
                Err(e)
            }
        }
    }
    /// Lanza un programa arbitrario que hable el protocolo por stdio (tests, otros transportes).
    pub fn spawn_with(program: &str, args: &[&str], app: &str) -> Result<Self, HelperError> {
        Self::spawn_with_timeout(program, args, app, HANDSHAKE_TIMEOUT)
    }
    /// Como [`spawn_with`](Self::spawn_with) con tope de handshake explícito (tests). Si vence, el proceso se mata y recoge.
    pub fn spawn_with_timeout(
        program: &str,
        args: &[&str],
        app: &str,
        timeout: Duration,
    ) -> Result<Self, HelperError> {
        let mut child = agm_git::proc::command(program)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(HelperError::Io(io::Error::other(
                "el helper no abrió stdio",
            )));
        };
        match Self::connect_timeout(stdout, stdin, app, timeout) {
            Ok(mut c) => {
                c.child = Some(child);
                Ok(c)
            }
            Err(e) => {
                // Handshake fallido o vencido: se mata Y se recoge el proceso (sin `wsl.exe` huérfano ni zombi).
                let _ = child.kill();
                let _ = child.wait();
                Err(e)
            }
        }
    }
}

impl<W: Write> Drop for HelperClient<W> {
    fn drop(&mut self) {
        if let Some(c) = self.child.as_mut() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Ruta del helper de depuración. Los tests que lo usan están `#[ignore]` (salen como "ignored" en el resumen de
    /// `cargo test`, nunca como `ok` sin ejecutarse) y se ejecutan con `--include-ignored` (scripts/check.sh) tras
    /// `cargo build -p agm-helper`; si el binario falta, el test FALLA en lugar de pasar en silencio.
    pub(crate) fn helper_debug_bin() -> &'static str {
        let bin = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/debug/agm-helper");
        assert!(
            std::path::Path::new(bin).exists(),
            "falta target/debug/agm-helper (cargo build -p agm-helper)"
        );
        bin
    }

    pub(crate) fn fake_reply(proto: u32) -> Vec<u8> {
        let mut b = Frame::new(0x7E, 0, vec![1]).encode(); // desconocido previo
        b.extend(
            Frame::json(
                HELLO_OK,
                0,
                &HelloOk {
                    proto,
                    helper_version: "9.9.9".into(),
                    features: vec![],
                },
            )
            .encode(),
        );
        b
    }

    #[test]
    fn diagnostico_176_no_pide_huella_a_un_helper_antiguo() {
        let sink = Sink::default();
        let mut client = HelperClient::connect(
            std::io::Cursor::new(reply_with(&[FEATURE_TRANSCRIPTS])),
            sink.clone(),
            "test",
        )
        .unwrap();
        let after_hello = sink.0.lock().unwrap().len();
        assert_eq!(
            client.request_build().unwrap_err().kind(),
            io::ErrorKind::Unsupported
        );
        assert_eq!(sink.0.lock().unwrap().len(), after_hello);
    }

    #[test]
    fn proto_distinto_avisa_e_ignora() {
        let r = std::io::Cursor::new(fake_reply(2));
        match HelperClient::connect(r, Vec::new(), "t") {
            Err(HelperError::ProtoMismatch {
                app: 1,
                helper: 2,
                helper_version,
            }) => assert_eq!(helper_version, "9.9.9"),
            Err(e) => panic!("{e}"),
            Ok(_) => panic!("debió rechazar el helper"),
        }
    }

    #[test]
    fn spawn_wsl_invoca_por_ruta() {
        assert_eq!(WSL_HELPER_CMD, "exec ~/.local/bin/agm-helper --stdio");
    }

    #[test]
    fn proto_igual_conecta_y_escribe_hello() {
        let c =
            HelperClient::connect(std::io::Cursor::new(fake_reply(1)), Vec::new(), "t").unwrap();
        assert_eq!(c.helper_version, "9.9.9");
    }

    /// Story 90: un helper que no contesta al Hello devuelve `HelloTimeout` a tiempo y su proceso queda terminado.
    #[cfg(unix)]
    #[test]
    fn helper_mudo_vence_el_timeout_y_se_mata_el_proceso() {
        let d = std::env::temp_dir().join(format!("agm-t90-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let pidf = d.join("pid");
        let cmd = format!("echo $$ > {}; exec sleep 60", pidf.display());
        let t0 = Instant::now();
        let r =
            HelperClient::spawn_with_timeout("sh", &["-c", &cmd], "t", Duration::from_millis(400));
        let dt = t0.elapsed();
        assert!(
            matches!(r, Err(HelperError::HelloTimeout(_))),
            "{:?}",
            r.err()
        );
        assert!(
            dt >= Duration::from_millis(350) && dt < Duration::from_secs(3),
            "{dt:?}"
        );
        let pid = std::fs::read_to_string(&pidf).unwrap().trim().to_string();
        std::thread::sleep(Duration::from_millis(100));
        assert!(
            !std::path::Path::new(&format!("/proc/{pid}")).exists(),
            "el helper mudo sigue vivo (pid {pid})"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Story 90: un helper lento pero dentro del tope conecta.
    #[cfg(unix)]
    #[test]
    fn helper_lento_dentro_del_tope_conecta() {
        let d = std::env::temp_dir().join(format!("agm-t90b-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("reply.bin");
        std::fs::write(&f, fake_reply(1)).unwrap();
        let cmd = format!("sleep 0.3; cat {}; exec sleep 5", f.display());
        let r = HelperClient::spawn_with_timeout("sh", &["-c", &cmd], "t", Duration::from_secs(3));
        assert!(r.is_ok(), "{:?}", r.err());
        drop(r);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn sin_respuesta_es_no_hello() {
        assert!(matches!(
            HelperClient::connect(std::io::Cursor::new(Vec::new()), Vec::new(), "t"),
            Err(HelperError::NoHello)
        ));
    }

    /// Story 81: un helper sin `stat` (anterior) no recibe NINGUNA trama 0x13; con la feature, sale `STAT_REQ` con las rutas.
    #[test]
    fn stat_sin_la_feature_no_envia_nada_y_con_ella_envia_0x13() {
        let w = Sink::default();
        let mut c = HelperClient::connect(
            std::io::Cursor::new(reply_with(&[FEATURE_TMUX, FEATURE_READ_FILE])),
            w.clone(),
            "t",
        )
        .unwrap();
        let tras_hello = w.0.lock().unwrap().len();
        let e = c.stat(&["/a".into()]).unwrap_err();
        assert_eq!(e.kind(), std::io::ErrorKind::Unsupported);
        assert_eq!(
            w.0.lock().unwrap().len(),
            tras_hello,
            "no salió ninguna trama tras el Hello"
        );
        assert!(!c.has_stat());
        let w = Sink::default();
        let mut c = HelperClient::connect(
            std::io::Cursor::new(reply_with(&[FEATURE_STAT])),
            w.clone(),
            "t",
        )
        .unwrap();
        let hello = w.0.lock().unwrap().len();
        let rutas: Vec<String> = vec!["/a".into(), "/b".into()];
        let id = c.stat(&rutas).unwrap();
        assert_eq!(
            c.stat(&vec!["/x".to_string(); STAT_MAX_PATHS + 1])
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::InvalidInput
        );
        let bytes = w.0.lock().unwrap()[hello..].to_vec();
        let f = Frame::read_from(&mut &bytes[..]).unwrap().unwrap();
        assert_eq!((f.ty, f.id), (STAT_REQ, id));
        assert_eq!(
            serde_json::from_slice::<StatReq>(&f.payload).unwrap().paths,
            rutas
        );
    }

    #[test]
    fn transcripts_sin_la_feature_no_envia_nada_y_con_ella_envia_0x17() {
        let w = Sink::default();
        let mut c = HelperClient::connect(
            std::io::Cursor::new(reply_with(&[FEATURE_STAT])),
            w.clone(),
            "t",
        )
        .unwrap();
        let tras_hello = w.0.lock().unwrap().len();
        let req = TranscriptReq {
            op: TRANSCRIPT_OP_CTX.into(),
            paths: vec!["/a.jsonl".into()],
            ..Default::default()
        };
        let e = c.transcripts(&req).unwrap_err();
        assert_eq!(e.kind(), std::io::ErrorKind::Unsupported);
        assert_eq!(w.0.lock().unwrap().len(), tras_hello);
        let w = Sink::default();
        let mut c = HelperClient::connect(
            std::io::Cursor::new(reply_with(&[FEATURE_TRANSCRIPTS])),
            w.clone(),
            "t",
        )
        .unwrap();
        let tras_hello = w.0.lock().unwrap().len();
        c.transcripts(&req).unwrap();
        let b = w.0.lock().unwrap()[tras_hello..].to_vec();
        assert_eq!(b[0], TRANSCRIPT_REQ, "{b:?}");
    }

    #[test]
    fn capture_sin_la_feature_no_envia_nada_y_con_ella_envia_0x18() {
        let req = CaptureReq {
            socket: "agm".into(),
            session: "p-1".into(),
            query: "x".into(),
            case_sensitive: false,
        };
        let w = Sink::default();
        let mut c = HelperClient::connect(
            std::io::Cursor::new(reply_with(&[FEATURE_TRANSCRIPTS])),
            w.clone(),
            "t",
        )
        .unwrap();
        let n = w.0.lock().unwrap().len();
        assert_eq!(
            c.capture(&req).unwrap_err().kind(),
            std::io::ErrorKind::Unsupported
        );
        assert_eq!(w.0.lock().unwrap().len(), n);
        let w = Sink::default();
        let mut c = HelperClient::connect(
            std::io::Cursor::new(reply_with(&[FEATURE_CAPTURE])),
            w.clone(),
            "t",
        )
        .unwrap();
        let n = w.0.lock().unwrap().len();
        c.capture(&req).unwrap();
        assert_eq!(w.0.lock().unwrap()[n..][0], CAPTURE_REQ);
    }

    #[test]
    fn history_sin_feature_devuelve_requiere_actualizar_y_con_ella_envia() {
        let w = Sink::default();
        let mut c = HelperClient::connect(
            std::io::Cursor::new(reply_with(&[FEATURE_STAT])),
            w.clone(),
            "t",
        )
        .unwrap();
        let n = w.0.lock().unwrap().len();
        assert_eq!(
            c.history("/x", 0, &[]).unwrap_err(),
            "requiere actualizar el helper"
        );
        assert_eq!(w.0.lock().unwrap().len(), n);
        let w = Sink::default();
        let mut c = HelperClient::connect(
            std::io::Cursor::new(reply_with(&[FEATURE_TRANSCRIPTS])),
            w.clone(),
            "t",
        )
        .unwrap();
        let n = w.0.lock().unwrap().len();
        c.history("/x", 0, &["ok-1".into(), "a'b".into()]).unwrap();
        let b = w.0.lock().unwrap()[n..].to_vec();
        assert_eq!(b[0], TRANSCRIPT_REQ);
        let txt = String::from_utf8_lossy(&b);
        assert!(
            txt.contains("\"history\"") && txt.contains("ok-1") && !txt.contains("a'b"),
            "{txt}"
        );
    }

    /// Escritor compartido para comprobar qué bytes salieron hacia el helper.
    #[derive(Clone, Default)]
    struct Sink(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);
    impl std::io::Write for Sink {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    fn reply_with(features: &[&str]) -> Vec<u8> {
        Frame::json(
            HELLO_OK,
            0,
            &HelloOk {
                proto: 1,
                helper_version: "0.0.1".into(),
                features: features.iter().map(|s| s.to_string()).collect(),
            },
        )
        .encode()
    }
    fn req() -> FsOpReq {
        FsOpReq {
            op: FsOpKind::Touch,
            src: vec![],
            dst: "/p/x".into(),
            conflict: FsConflict::Fail,
            root: "/p".into(),
            allow_src: vec![],
            permanent: false,
            keep_going: false,
        }
    }

    /// Story 46: un helper sin `fsops` (anterior) no recibe NINGUNA trama desconocida: el cliente informa «reinstala».
    #[test]
    fn fs_op_sin_la_feature_no_envia_nada_y_pide_reinstalar() {
        let w = Sink::default();
        let mut c = HelperClient::connect(
            std::io::Cursor::new(reply_with(&[FEATURE_WRITE_FILE])),
            w.clone(),
            "t",
        )
        .unwrap();
        let tras_hello = w.0.lock().unwrap().len();
        let e = c.fs_op(&req()).unwrap_err();
        assert_eq!(e.kind(), std::io::ErrorKind::Unsupported);
        assert!(e.to_string().contains("reinstálalo"), "{e}");
        c.fs_cancel(7).unwrap(); // tampoco emite nada
        assert_eq!(
            w.0.lock().unwrap().len(),
            tras_hello,
            "no salió ninguna trama tras el Hello"
        );
        assert!(!c.has_fsops());
    }

    #[test]
    fn usage_sin_la_feature_no_envia_nada_y_pide_reinstalar() {
        let w = Sink::default();
        let mut c = HelperClient::connect(
            std::io::Cursor::new(reply_with(&[FEATURE_FSOPS])),
            w.clone(),
            "t",
        )
        .unwrap();
        let tras_hello = w.0.lock().unwrap().len();
        let e = c.usage(&UsageReq::default()).unwrap_err();
        assert_eq!(e.kind(), std::io::ErrorKind::Unsupported);
        assert!(e.to_string().contains("reinstálalo"), "{e}");
        c.usage_cancel(3).unwrap();
        assert_eq!(w.0.lock().unwrap().len(), tras_hello);
        assert!(!c.has_usage());
    }

    #[test]
    fn usage_con_la_feature_envia_0x10_y_0x11() {
        let w = Sink::default();
        let mut c = HelperClient::connect(
            std::io::Cursor::new(reply_with(&[FEATURE_USAGE])),
            w.clone(),
            "t",
        )
        .unwrap();
        let hello = w.0.lock().unwrap().len();
        let rq = UsageReq {
            range: "7d".into(),
            since_ms: 5,
            until_ms: 0,
            ..Default::default()
        };
        let id = c.usage(&rq).unwrap();
        c.usage_cancel(id).unwrap();
        let bytes = w.0.lock().unwrap()[hello..].to_vec();
        let mut r = &bytes[..];
        let f1 = Frame::read_from(&mut r).unwrap().unwrap();
        assert_eq!((f1.ty, f1.id), (USAGE_REQ, id));
        assert_eq!(serde_json::from_slice::<UsageReq>(&f1.payload).unwrap(), rq);
        let f2 = Frame::read_from(&mut r).unwrap().unwrap();
        assert_eq!(f2.ty, USAGE_CANCEL);
        assert_eq!(
            serde_json::from_slice::<UsageCancel>(&f2.payload).unwrap(),
            UsageCancel { id }
        );
    }

    #[test]
    fn fs_op_con_la_feature_envia_las_tramas_0e_y_0f() {
        let w = Sink::default();
        let mut c = HelperClient::connect(
            std::io::Cursor::new(reply_with(&[FEATURE_FSOPS])),
            w.clone(),
            "t",
        )
        .unwrap();
        let hello = w.0.lock().unwrap().len();
        let id = c.fs_op(&req()).unwrap();
        c.fs_cancel(id).unwrap();
        let bytes = w.0.lock().unwrap()[hello..].to_vec();
        let mut r = &bytes[..];
        let f1 = Frame::read_from(&mut r).unwrap().unwrap();
        assert_eq!((f1.ty, f1.id), (FS_OP, id));
        assert_eq!(
            serde_json::from_slice::<FsOpReq>(&f1.payload).unwrap(),
            req()
        );
        let f2 = Frame::read_from(&mut r).unwrap().unwrap();
        assert_eq!(f2.ty, FS_CANCEL);
        assert_eq!(
            serde_json::from_slice::<FsCancel>(&f2.payload).unwrap(),
            FsCancel { id }
        );
    }

    /// Extremo a extremo con el binario real (si está compilado en target/debug).
    #[test]
    #[ignore = "requiere target/debug/agm-helper (Linux/WSL): scripts/check.sh usa --include-ignored"]
    fn extremo_a_extremo_con_helper_real() {
        let bin = helper_debug_bin();
        let dir = std::env::temp_dir().join(format!("agm-e2e-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("a")).unwrap();
        std::fs::write(dir.join("a/f.txt"), "x").unwrap();
        let mut c = HelperClient::spawn_isolated(bin, "t").unwrap();
        let id = c.list_tree(dir.to_str().unwrap(), true).unwrap();
        loop {
            match c
                .rx
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap()
            {
                Msg::TreeDone { id: i, done } if i == id => {
                    assert_eq!(done.count, 2);
                    break;
                }
                _ => {}
            }
        }
        // story 14: ReadFile (completo, truncado, directorio y ausente)
        std::fs::write(dir.join("g.txt"), "0123456789").unwrap();
        let mut ask = |path: &std::path::Path, max: u64| {
            let id = c.read_file(path.to_str().unwrap(), max).unwrap();
            loop {
                match c
                    .rx
                    .recv_timeout(std::time::Duration::from_secs(5))
                    .unwrap()
                {
                    Msg::FileData {
                        id: i,
                        truncated,
                        total,
                        data,
                    } if i == id => return Ok((truncated, total, data)),
                    Msg::Error { id: i, message, .. } if i == id => return Err(message),
                    _ => {}
                }
            }
        };
        assert_eq!(
            ask(&dir.join("g.txt"), 100).unwrap(),
            (false, 10, b"0123456789".to_vec())
        );
        assert_eq!(
            ask(&dir.join("g.txt"), 4).unwrap(),
            (true, 10, b"0123".to_vec())
        );
        assert!(ask(&dir, 4).is_err());
        assert!(ask(&dir.join("nope"), 4).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
    /// Story 26, extremo a extremo con el helper real: HookEvent llega por `rx` y `hook_decide` desbloquea el hook.
    #[test]
    #[ignore = "requiere target/debug/agm-helper (Linux/WSL): scripts/check.sh usa --include-ignored"]
    fn hooks_extremo_a_extremo_con_helper_real() {
        use std::io::Write;
        let bin = helper_debug_bin();
        let xdg = std::env::temp_dir().join(format!("agm-e2e-hook-{}", std::process::id()));
        std::fs::create_dir_all(&xdg).unwrap();
        let xdg_s = xdg.to_str().unwrap().to_string();
        let spawn = || {
            HelperClient::spawn_with(
                "env",
                &[
                    &format!("XDG_RUNTIME_DIR={xdg_s}"),
                    "AGM_NO_CLAUDE_VERSION=1",
                    bin,
                    "--stdio",
                ],
                "t",
            )
            .unwrap()
        };
        let mut c = spawn();
        assert!(c.has_hooks() && !c.hooks_busy());
        let busy = spawn(); // S34: un único receptor por socket
        assert!(!busy.has_hooks() && busy.hooks_busy());
        let mut hook = std::process::Command::new(bin)
            .args(["hook", "PermissionRequest"])
            .env("XDG_RUNTIME_DIR", &xdg)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let fx = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/hooks/PermissionRequest.bash.json"
        ))
        .unwrap();
        hook.stdin.take().unwrap().write_all(fx.as_bytes()).unwrap();
        let ev = loop {
            if let Msg::HookEvent(e) =
                c.rx.recv_timeout(std::time::Duration::from_secs(5))
                    .unwrap()
            {
                break e;
            }
        };
        let p = crate::claude::parse(&ev);
        assert_eq!(p.kind, crate::claude::Kind::PermissionRequest);
        assert!(c.hook_decide(ev.seq, Decision::Allow, None).unwrap());
        let out = hook.wait_with_output().unwrap();
        assert!(out.status.success());
        assert_eq!(
            String::from_utf8_lossy(&out.stdout).trim(),
            crate::claude::permission_output(ev.seq, Decision::Allow, None).unwrap()
        );
        let _ = std::fs::remove_dir_all(xdg);
    }

    /// Story 28, criterio 5 con el helper real: un `PermissionRequest` llega al modelo del panel y el snapshot sale en < 1 s.
    #[test]
    #[ignore = "requiere target/debug/agm-helper (Linux/WSL): scripts/check.sh usa --include-ignored"]
    fn permission_request_llega_al_panel_en_menos_de_1s() {
        use std::io::Write;
        let bin = helper_debug_bin();
        let mut c = HelperClient::spawn_isolated(bin, "t").unwrap();
        assert!(c.has_hooks());
        let xdg = c.iso_dir.clone().expect("spawn_isolated fija iso_dir");
        let mut book = crate::panel::SessionBook::new();
        book.set_projects(vec![crate::panel::ProjectRoot {
            id: "p".into(),
            path: "/tmp/spike18/proj".into(),
        }]);
        book.on_connect();
        let _ = book.take_changed();
        let fx = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/hooks/PermissionRequest.bash.json"
        ))
        .unwrap();
        let t0 = std::time::Instant::now();
        let mut hook = std::process::Command::new(bin)
            .args(["hook", "PermissionRequest"])
            .env("XDG_RUNTIME_DIR", &xdg)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        hook.stdin.take().unwrap().write_all(fx.as_bytes()).unwrap();
        let ev = loop {
            if let Msg::HookEvent(e) =
                c.rx.recv_timeout(std::time::Duration::from_secs(5))
                    .unwrap()
            {
                break e;
            }
        };
        assert!(book.apply_hook(&crate::claude::parse(&ev), 1_000));
        let snap = book.take_changed().expect("snapshot");
        assert!(
            t0.elapsed() < std::time::Duration::from_secs(1),
            "{:?}",
            t0.elapsed()
        );
        assert_eq!(
            snap.projects[0].state,
            Some(crate::panel::SessionState::WaitingPermission)
        );
        assert_eq!(
            snap.projects[0].sessions[0].pending.as_ref().unwrap().tool,
            "Bash"
        );
        assert!(c.hook_decide(ev.seq, Decision::Deny, Some("test")).unwrap());
        let _ = hook.wait_with_output();
    }

    /// S26-D1: ningún test/ejemplo/bench puede lanzar el helper con `--stdio` sin aislar `XDG_RUNTIME_DIR` (tomaría el
    /// `hook.sock` real del usuario). Solo se admite `spawn_isolated`, o un `env XDG_RUNTIME_DIR=` / script con la variable.
    #[test]
    fn nadie_lanza_helper_stdio_sin_aislar() {
        fn walk(d: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, out);
                } else if p.extension().is_some_and(|x| x == "rs") {
                    out.push(p);
                }
            }
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut files = vec![];
        for sub in ["src", "tests", "examples", "benches"] {
            walk(&root.join(sub), &mut files);
        }
        let bare = format!("[\"--{}\"]", "stdio"); // el literal partido evita que este test se detecte a sí mismo
        let mut bad = vec![];
        for f in &files {
            for (i, l) in std::fs::read_to_string(f).unwrap().lines().enumerate() {
                let t = l.trim_start();
                if !t.starts_with("//")
                    && (l.contains(&bare)
                        || (l.contains("--stdio")
                            && l.contains("exec")
                            && !l.contains("XDG_RUNTIME_DIR")
                            && !l.contains("env_xdg")))
                {
                    bad.push(format!("{}:{}: {}", f.display(), i + 1, l.trim()));
                }
            }
        }
        // las únicas apariciones legítimas están en `spawn_with("env", [.., "--stdio"])` (no coinciden con `bare`) y en WSL_HELPER_CMD (no es test)
        let bad: Vec<_> = bad
            .into_iter()
            .filter(|b| !b.contains("WSL_HELPER_CMD"))
            .collect();
        assert!(bad.is_empty(), "lanzan el helper --stdio sin XDG_RUNTIME_DIR propio (usa HelperClient::spawn_isolated):\n{}", bad.join("\n"));
    }
}
