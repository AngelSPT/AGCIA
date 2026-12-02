//! Estado de git por exec directo (story 27, architecture §4/§5/§8.2).
//! - Nunca pasa por un shell: `git` con `current_dir(root)` y argumentos fijos; la ruta no se interpola en ninguna cadena.
//! - `GIT_OPTIONAL_LOCKS=0` (el `status` no escribe el índice, así no dispara a su propio vigilante), `LC_ALL=C`,
//!   sin prompts, y `core.fsmonitor=false` (un repo ajeno no ejecuta un hook de `.git/config` al consultarlo).
//! - Timeout duro (2 s para git) y tope de salida; un git colgado se mata y responde `Timeout`.
pub mod proc;
use agm_proto::{GitFile, GitInfo, GIT_MAX_FILES};
mod lockok;
use lockok::LockOk;
use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Tiempo máximo de `git status`.
pub const GIT_TIMEOUT: Duration = Duration::from_secs(2);
/// Tope de bytes de stdout que se conservan (el resto se descarta leyéndolo, para no bloquear al hijo).
pub const OUTPUT_CAP: usize = 32 << 20;

/// Por qué no hay `GitInfo`. `code()` es el `ErrorMsg::code` de la trama.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitFail {
    /// La carpeta no es un repositorio.
    NoRepo,
    /// No hay ejecutable `git` (en Windows: «n/d», S36).
    NoGit,
    /// `git` no terminó a tiempo (se mató).
    Timeout,
    /// La raíz no es una ruta absoluta de una carpeta existente.
    BadRoot(String),
    /// Story 141: la ruta de `show_head` no es relativa o sale de la raíz (`..`, absoluta, NUL).
    BadPath(String),
    /// Cualquier otro fallo de git (propiedad dudosa, índice corrupto…).
    Failed(String),
}
impl GitFail {
    pub fn code(&self) -> &'static str {
        match self {
            GitFail::NoRepo => agm_proto::CODE_NOREPO,
            GitFail::NoGit => "nogit",
            GitFail::Timeout => "timeout",
            GitFail::BadRoot(_) => "noroot",
            GitFail::BadPath(_) => agm_proto::CODE_BADREQ,
            GitFail::Failed(_) => "failed",
        }
    }
    pub fn message(&self) -> String {
        match self {
            GitFail::NoRepo => "no es un repositorio git".into(),
            GitFail::NoGit => "git no está instalado".into(),
            GitFail::Timeout => format!("git no respondió en {} s", GIT_TIMEOUT.as_secs()),
            GitFail::BadRoot(m) | GitFail::BadPath(m) | GitFail::Failed(m) => m.clone(),
        }
    }
}

/// Salida de un proceso acotado.
#[derive(Debug)]
pub struct Captured {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
    /// stdout superó `cap`.
    pub truncated: bool,
    pub stderr: Vec<u8>,
}
#[derive(Debug)]
pub enum ExecError {
    /// El ejecutable no existe.
    NotFound,
    Timeout,
    Io(String),
}

struct Drain {
    buf: Arc<Mutex<Vec<u8>>>,
    over: Arc<std::sync::atomic::AtomicBool>,
    done: Arc<std::sync::atomic::AtomicBool>,
}
fn drain<R: Read + Send + 'static>(mut r: R, cap: usize) -> Drain {
    let d = Drain {
        buf: Arc::default(),
        over: Arc::default(),
        done: Arc::default(),
    };
    let (buf, over, done) = (d.buf.clone(), d.over.clone(), d.done.clone());
    std::thread::spawn(move || {
        let mut chunk = [0u8; 64 * 1024];
        while let Ok(n) = r.read(&mut chunk) {
            if n == 0 {
                break;
            }
            let mut b = buf.lock_ok();
            let room = cap.saturating_sub(b.len());
            b.extend_from_slice(&chunk[..n.min(room)]);
            if n > room {
                over.store(true, std::sync::atomic::Ordering::SeqCst);
            }
        }
        done.store(true, std::sync::atomic::Ordering::SeqCst);
    });
    d
}
impl Drain {
    /// Espera un poco a que el lector termine (un nieto podría mantener la tubería abierta) y devuelve lo leído.
    fn finish(self) -> (Vec<u8>, bool) {
        let end = Instant::now() + Duration::from_millis(300);
        while !self.done.load(std::sync::atomic::Ordering::SeqCst) && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(2));
        }
        let v = std::mem::take(&mut *self.buf.lock_ok());
        (v, self.over.load(std::sync::atomic::Ordering::SeqCst))
    }
}

/// Mata al hijo y a todos sus descendientes. Unix: `killpg(SIGKILL)` del grupo que creó `process_group(0)` (pgid = pid).
/// Windows: sin Job Object (el crate `windows` del árbol no trae esas features); se usa `taskkill /T /F` (mata el árbol
/// por pid) como mejor esfuerzo: un descendiente que ya se desvinculó de su padre podría sobrevivir (limitación documentada).
fn kill_tree(child: &mut Child) {
    #[cfg(unix)]
    {
        // SAFETY: llamada FFI sin punteros; el pgid es el del hijo recién creado y aún no reaprovechado (sin `wait` previo).
        unsafe {
            libc::killpg(child.id() as libc::pid_t, libc::SIGKILL);
        }
    }
    #[cfg(windows)]
    {
        let _ = proc::command("taskkill")
            .args(["/T", "/F", "/PID", &child.id().to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
}

/// Ejecuta `cmd` (exec directo) con stdin nulo, salida acotada y un timeout duro: al vencer, mata al hijo y devuelve
/// `Timeout` sin esperar a sus nietos (los lectores quedan desacoplados).
pub fn exec(mut cmd: Command, timeout: Duration, cap: usize) -> Result<Captured, ExecError> {
    // La ventana de consola la evita `proc::command` (FR-32): quien llama construye `cmd` con él.
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0); // grupo propio: al vencer el timeout se mata todo el grupo (git/claude y sus hijos)
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child: Child = cmd.spawn().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            ExecError::NotFound
        } else {
            ExecError::Io(e.to_string())
        }
    })?;
    let out = drain(child.stdout.take().expect("stdout"), cap);
    let err = drain(child.stderr.take().expect("stderr"), 64 * 1024);
    let end = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if Instant::now() >= end => {
                kill_tree(&mut child);
                let _ = child.wait();
                return Err(ExecError::Timeout);
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(2)),
            Err(e) => return Err(ExecError::Io(e.to_string())),
        }
    };
    let (stdout, truncated) = out.finish();
    let (stderr, _) = err.finish();
    Ok(Captured {
        status,
        stdout,
        truncated,
        stderr,
    })
}

/// Story 141 (FR-98, S312/S315): contenido de `HEAD:<rel>` de un archivo bajo `root` (carpeta absoluta, dentro de un repo).
/// - `rel` se sanea: relativa, con `/` o `\`, sin `..`, sin NUL ni prefijo de unidad; si no, `BadPath`.
/// - Nunca pasa por un shell: `git show HEAD:./<rel>` por vector de argumentos con `current_dir(root)` (la ruta es del repo, no se
///   interpola). Si `root/rel` existe en disco y es un enlace simbólico, o resuelve fuera de `root`, no hay base (`found:false`).
/// - Sin repo, sin git, sin seguimiento o repo sin commits ⇒ `found:false` (no es error). Timeout ⇒ `GitFail::Timeout`.
/// - Binario (NUL en los primeros 8000 bytes) o más de [`agm_proto::GIT_SHOW_MAX_BYTES`] ⇒ `found:false` con `binary`/`truncated`.
pub fn show_head(root: &Path, rel: &str) -> Result<agm_proto::GitShowData, GitFail> {
    show_head_with(
        root,
        rel,
        "git",
        Duration::from_millis(agm_proto::GIT_SHOW_TIMEOUT_MS),
    )
}

/// Normaliza `rel` a componentes seguros unidos con `/`.
fn clean_rel(rel: &str) -> Result<String, GitFail> {
    let bad = |why: &str| GitFail::BadPath(format!("ruta no válida ({why})"));
    if rel.is_empty() || rel.contains('\0') {
        return Err(bad("vacía o con NUL"));
    }
    let n = rel.replace('\\', "/");
    if n.starts_with('/') || n.as_bytes().get(1) == Some(&b':') {
        return Err(bad("absoluta"));
    }
    let mut parts = Vec::new();
    for c in n.split('/') {
        match c {
            "" | "." => {}
            ".." => return Err(bad("contiene ..")),
            c => parts.push(c),
        }
    }
    if parts.is_empty() {
        return Err(bad("vacía"));
    }
    Ok(parts.join("/"))
}

/// Como [`show_head`] con el ejecutable y el timeout elegidos (tests).
pub fn show_head_with(
    root: &Path,
    rel: &str,
    git: &str,
    timeout: Duration,
) -> Result<agm_proto::GitShowData, GitFail> {
    let none = agm_proto::GitShowData::default();
    let rel = clean_rel(rel)?;
    if !root.is_absolute() || !root.is_dir() {
        return Err(GitFail::BadRoot(format!(
            "la raíz no es una carpeta absoluta existente: {}",
            root.display()
                .to_string()
                .chars()
                .take(200)
                .collect::<String>()
        )));
    }
    let full = root.join(&rel);
    if let Ok(md) = std::fs::symlink_metadata(&full) {
        if md.file_type().is_symlink() {
            return Ok(none);
        }
        match (full.canonicalize(), root.canonicalize()) {
            (Ok(f), Ok(r)) if f.starts_with(&r) => {}
            _ => return Ok(none),
        }
    }
    // Un componente intermedio que sea un enlace a otro sitio también acaba fuera: lo cubre el `canonicalize` de arriba cuando el
    // archivo existe; si no existe en disco (borrado), git solo lee su blob de HEAD y no toca el sistema de archivos.
    let mut cmd = proc::command(git);
    cmd.args(["-c", "core.fsmonitor=false", "show"])
        .arg(format!("HEAD:./{rel}"))
        .current_dir(root)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE");
    let cap = agm_proto::GIT_SHOW_MAX_BYTES;
    let out = match exec(cmd, timeout, cap) {
        Ok(o) => o,
        Err(ExecError::NotFound) => return Ok(none),
        Err(ExecError::Timeout) => return Err(GitFail::Timeout),
        Err(ExecError::Io(m)) => return Err(GitFail::Failed(m)),
    };
    if !out.status.success() {
        // fuera de repo, sin seguimiento, sin commits, ruta inexistente en HEAD…: sin base
        return Ok(none);
    }
    if out.truncated {
        return Ok(agm_proto::GitShowData {
            truncated: true,
            ..none
        });
    }
    if out.stdout.iter().take(8000).any(|&b| b == 0) {
        return Ok(agm_proto::GitShowData {
            binary: true,
            ..none
        });
    }
    Ok(agm_proto::GitShowData {
        found: true,
        text: String::from_utf8_lossy(&out.stdout).into_owned(),
        ..none
    })
}

/// Tope de entradas ignoradas que se devuelven (el resto no se atenúa).
const IGNORED_MAX: usize = 1000;

/// `git status --porcelain=v2 --branch -z` en `root` (ruta absoluta de una carpeta existente).
pub fn status(root: &Path) -> Result<GitInfo, GitFail> {
    status_with(root, "git", GIT_TIMEOUT)
}

/// Igual que [`status`] con el ejecutable y el timeout elegidos (tests).
pub fn status_with(root: &Path, git: &str, timeout: Duration) -> Result<GitInfo, GitFail> {
    if !root.is_absolute() || !root.is_dir() {
        return Err(GitFail::BadRoot(format!(
            "la raíz no es una carpeta absoluta existente: {}",
            root.display()
                .to_string()
                .chars()
                .take(200)
                .collect::<String>()
        )));
    }
    let mut cmd = proc::command(git);
    cmd.args([
        "-c",
        "core.fsmonitor=false",
        "status",
        "--porcelain=v2",
        "--branch",
        "--ignored=matching",
        "-z",
    ])
    .current_dir(root)
    .env("GIT_OPTIONAL_LOCKS", "0")
    .env("GIT_TERMINAL_PROMPT", "0")
    .env("LC_ALL", "C")
    .env_remove("GIT_DIR")
    .env_remove("GIT_WORK_TREE")
    .env_remove("GIT_INDEX_FILE");
    let out = exec(cmd, timeout, OUTPUT_CAP).map_err(|e| match e {
        ExecError::NotFound => GitFail::NoGit,
        ExecError::Timeout => GitFail::Timeout,
        ExecError::Io(m) => GitFail::Failed(m),
    })?;
    if !out.status.success() {
        let msg = String::from_utf8_lossy(&out.stderr);
        if msg.contains("not a git repository") {
            return Err(GitFail::NoRepo);
        }
        return Err(GitFail::Failed(
            msg.lines()
                .next()
                .unwrap_or("git falló")
                .chars()
                .take(300)
                .collect(),
        ));
    }
    // Story 32 (QA 32 D3): si `root` es un subdirectorio del repo, las rutas de git son relativas a la raíz del repo;
    // se queda solo lo de dentro de `root` y se recortan. Sin prefijo (o si rev-parse falla) = comportamiento anterior.
    let prefix = show_prefix(root, git, timeout);
    let mut info = parse_porcelain_v2_in(&out.stdout, &prefix);
    if out.truncated {
        info.truncated = true; // salida cortada por el tope: los contadores son parciales
    }
    Ok(info)
}

/// Comando `git` de solo lectura sobre `root` (exec directo, sin shell; el entorno es el de `status`).
fn read_cmd(root: &Path, git: &str, args: &[&str]) -> Command {
    let mut cmd = proc::command(git);
    cmd.args([
        "-c",
        "core.fsmonitor=false",
        "-c",
        "log.showSignature=false",
    ])
    .args(args)
    .current_dir(root)
    .env("GIT_OPTIONAL_LOCKS", "0")
    .env("GIT_TERMINAL_PROMPT", "0")
    .env("LC_ALL", "C")
    .env_remove("GIT_DIR")
    .env_remove("GIT_WORK_TREE")
    .env_remove("GIT_INDEX_FILE");
    cmd
}

fn run_ok(cmd: Command, timeout: Duration) -> Result<Captured, GitFail> {
    exec(cmd, timeout, OUTPUT_CAP).map_err(|e| match e {
        ExecError::NotFound => GitFail::NoGit,
        ExecError::Timeout => GitFail::Timeout,
        ExecError::Io(m) => GitFail::Failed(m),
    })
}

/// Story 65 (FR-46, S123): rama y commits de HEAD posteriores a `since_secs` (segundos UNIX; la UI pasa la medianoche de su
/// zona horaria, así que «del día» no depende de la zona del proceso). Solo recuento y asuntos. Nunca falla: el motivo va en
/// `WorkRepo::state` (`norepo`, `nogit`, `timeout`, `noroot`, `failed`). `root` es una ruta absoluta que no se interpola en
/// ningún comando (solo `current_dir`), así que un nombre con espacios, comillas o `-` inicial es inocuo.
pub fn work_repo(root: &Path, since_secs: u64) -> agm_proto::WorkRepo {
    work_repo_with(root, "git", GIT_TIMEOUT, since_secs)
}

pub fn work_repo_with(
    root: &Path,
    git: &str,
    timeout: Duration,
    since_secs: u64,
) -> agm_proto::WorkRepo {
    let mut w = agm_proto::WorkRepo {
        root: root.to_string_lossy().into_owned(),
        ..Default::default()
    };
    match day_log(root, git, timeout, since_secs, &mut w) {
        Ok(()) => w.state = "ok".into(),
        Err(f) => w.state = f.code().into(),
    }
    w
}

fn day_log(
    root: &Path,
    git: &str,
    timeout: Duration,
    since_secs: u64,
    w: &mut agm_proto::WorkRepo,
) -> Result<(), GitFail> {
    if !root.is_absolute() || !root.is_dir() {
        return Err(GitFail::BadRoot(
            "la raíz no es una carpeta absoluta existente".into(),
        ));
    }
    let fail = |o: &Captured| {
        let msg = String::from_utf8_lossy(&o.stderr);
        if msg.contains("not a git repository") {
            GitFail::NoRepo
        } else {
            GitFail::Failed(
                msg.lines()
                    .next()
                    .unwrap_or("git falló")
                    .chars()
                    .take(300)
                    .collect(),
            )
        }
    };
    // Rama: `symbolic-ref` funciona también en un repo sin commits; HEAD desacoplado => hash corto.
    let o = run_ok(
        read_cmd(root, git, &["symbolic-ref", "--short", "-q", "HEAD"]),
        timeout,
    )?;
    if o.status.success() {
        w.branch = String::from_utf8_lossy(&o.stdout)
            .trim_end_matches(['\r', '\n'])
            .to_string();
    } else if o.stderr.is_empty() && o.status.code() == Some(1) {
        let o = run_ok(
            read_cmd(root, git, &["rev-parse", "--short", "HEAD"]),
            timeout,
        )?;
        if o.status.success() {
            w.branch = String::from_utf8_lossy(&o.stdout).trim().to_string();
            w.detached = true;
        }
    } else {
        return Err(fail(&o));
    }
    let since = format!("--since={since_secs}");
    let o = run_ok(
        read_cmd(
            root,
            git,
            &["log", "-z", "--format=%s", "-n", "1000", &since, "HEAD"],
        ),
        timeout,
    )?;
    if !o.status.success() {
        let msg = String::from_utf8_lossy(&o.stderr);
        if msg.contains("does not have any commits") || msg.contains("unknown revision") {
            return Ok(()); // repo recién creado
        }
        return Err(fail(&o));
    }
    for sub in o.stdout.split(|b| *b == 0).filter(|s| !s.is_empty()) {
        w.commits += 1;
        if w.subjects.len() < agm_proto::WORK_MAX_SUBJECTS {
            w.subjects.push(
                String::from_utf8_lossy(sub)
                    .trim()
                    .chars()
                    .take(agm_proto::WORK_SUBJECT_CHARS)
                    .collect(),
            );
        }
    }
    Ok(())
}

/// `git rev-parse --show-prefix`: ruta de `root` dentro del repo (`"proj/"`), vacía en la raíz o si falla.
fn show_prefix(root: &Path, git: &str, timeout: Duration) -> String {
    let mut cmd = proc::command(git);
    cmd.args(["rev-parse", "--show-prefix"])
        .current_dir(root)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("LC_ALL", "C")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE");
    match exec(cmd, timeout, 4096) {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout)
            .trim_end_matches(['\r', '\n'])
            .to_string(),
        _ => String::new(),
    }
}

/// Interpreta la salida de `git status --porcelain=v2 --branch -z`. Tolerante: registros desconocidos se ignoran.
pub fn parse_porcelain_v2(out: &[u8]) -> GitInfo {
    parse_porcelain_v2_in(out, "")
}

/// Como [`parse_porcelain_v2`] para un proyecto que vive en `prefix` (con `/` final) dentro del repo: descarta lo que
/// queda fuera (tampoco cuenta en los contadores) y recorta el prefijo de las rutas.
pub fn parse_porcelain_v2_in(out: &[u8], prefix: &str) -> GitInfo {
    let mut info = GitInfo::default();
    let mut toks = out.split(|b| *b == 0);
    while let Some(t) = toks.next() {
        let t = String::from_utf8_lossy(t);
        let t: &str = &t;
        if let Some(h) = t.strip_prefix("# ") {
            let mut it = h.splitn(2, ' ');
            match (it.next(), it.next()) {
                (Some("branch.head"), Some(v)) => info.branch = v.to_string(),
                (Some("branch.upstream"), Some(v)) => info.upstream = Some(v.to_string()),
                (Some("branch.ab"), Some(v)) => {
                    for p in v.split(' ') {
                        if let Some(n) = p.strip_prefix('+') {
                            info.ahead = n.parse().unwrap_or(0);
                        } else if let Some(n) = p.strip_prefix('-') {
                            info.behind = n.parse().unwrap_or(0);
                        }
                    }
                }
                _ => {}
            }
            continue;
        }
        let (xy, path) = match t.as_bytes().first() {
            Some(b'1') => (t.get(2..4), t.splitn(9, ' ').nth(8)),
            Some(b'2') => {
                let r = (t.get(2..4), t.splitn(10, ' ').nth(9));
                toks.next(); // ruta de origen del renombrado/copia (campo NUL aparte)
                r
            }
            Some(b'u') => (t.get(2..4), t.splitn(11, ' ').nth(10)),
            Some(b'?') => (Some("??"), t.get(2..)),
            Some(b'!') => {
                // Story 62: ignorados (`! ruta`); carpetas con `/` final, sin enumerar su contenido. No cuentan en `total`.
                if let Some(p) = t.get(2..).and_then(|p| p.strip_prefix(prefix)) {
                    info.ignored_dirs.push(p.to_string());
                }
                continue;
            }
            _ => continue, // lo desconocido
        };
        let (Some(xy), Some(path)) = (xy, path) else {
            continue;
        };
        let Some(path) = path.strip_prefix(prefix) else {
            continue;
        };
        let (x, y) = (&xy[..1], &xy[1..]);
        info.total += 1;
        match t.as_bytes()[0] {
            b'?' => info.untracked += 1,
            b'u' => info.conflicted += 1,
            _ => {
                if x != "." {
                    info.staged += 1;
                }
                if y != "." {
                    info.modified += 1;
                }
            }
        }
        if info.files.len() < GIT_MAX_FILES {
            info.files.push(GitFile {
                p: path.to_string(),
                x: x.to_string(),
                y: y.to_string(),
            });
        } else {
            info.truncated = true;
        }
    }
    // QA 62: el tope se aplica tras ordenar por profundidad (estable): si hay más de IGNORED_MAX, caen los más hondos y no
    // un `target/` o `node_modules/` de la raíz que el estado lista después en orden alfabético.
    if info.ignored_dirs.len() > IGNORED_MAX {
        info.ignored_dirs
            .sort_by_key(|p| p.trim_end_matches('/').matches('/').count());
        info.ignored_dirs.truncate(IGNORED_MAX);
    }
    info
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git_ok(dir: &Path, args: &[&str]) {
        let st = std::process::Command::new("git")
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .current_dir(dir)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .output()
            .unwrap();
        assert!(
            st.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&st.stderr)
        );
    }

    /// Story 141: HEAD devuelve la versión confirmada (no la del disco), con CRLF intacto; subcarpeta como raíz; casos sin base.
    #[test]
    fn show_head_contenido_y_casos_sin_base() {
        if std::process::Command::new("git")
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        git_ok(r, &["init", "-q"]);
        // repo sin commits: sin base
        std::fs::write(r.join("a.txt"), "uno\r\ndos\n").unwrap();
        assert!(!show_head(r, "a.txt").unwrap().found);
        std::fs::create_dir_all(r.join("sub")).unwrap();
        std::fs::write(r.join("sub/b.txt"), "bbb\n").unwrap();
        std::fs::write(r.join("bin.dat"), [1u8, 0, 2]).unwrap();
        git_ok(r, &["add", "."]);
        git_ok(r, &["commit", "-q", "-m", "x"]);
        std::fs::write(r.join("a.txt"), "cambiado\n").unwrap();
        let d1 = show_head(r, "a.txt").unwrap();
        assert!(d1.found && d1.text == "uno\r\ndos\n", "{d1:?}");
        // raíz en una subcarpeta del repo, ruta con `\` y `./`
        let d2 = show_head(&r.join("sub"), ".\\b.txt").unwrap();
        assert!(d2.found && d2.text == "bbb\n");
        // archivo nuevo sin seguimiento, inexistente: none sin error
        std::fs::write(r.join("nuevo.txt"), "n").unwrap();
        assert!(!show_head(r, "nuevo.txt").unwrap().found);
        assert!(!show_head(r, "nada/x.txt").unwrap().found);
        // binario
        let b = show_head(r, "bin.dat").unwrap();
        assert!(!b.found && b.binary);
        // fuera de git
        let fuera = tempfile::tempdir().unwrap();
        std::fs::write(fuera.path().join("f"), "x").unwrap();
        // (un tempdir bajo un repo ajeno daría otro resultado: se fuerza con GIT_CEILING no disponible; basta con comprobar que no falla)
        assert!(show_head(fuera.path(), "f").is_ok());
        // sin git: none
        let sg = show_head_with(r, "a.txt", "/no/existe/git", Duration::from_secs(2)).unwrap();
        assert!(!sg.found);
    }

    /// Story 141: saneado de la ruta (`..`, absolutas, vacías, NUL) y enlaces simbólicos que apuntan fuera de la raíz.
    #[test]
    fn show_head_rechaza_rutas_peligrosas_y_symlinks() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        for mala in [
            "../x",
            "a/../../x",
            "/etc/passwd",
            "",
            "a\0b",
            "C:/x",
            "..\\x",
            ".",
        ] {
            assert!(
                matches!(show_head(r, mala), Err(GitFail::BadPath(_))),
                "{mala:?} debía rechazarse"
            );
        }
        assert_eq!(GitFail::BadPath(String::new()).code(), "badreq");
        assert!(matches!(
            show_head(Path::new("relativa"), "a"),
            Err(GitFail::BadRoot(_))
        ));
        #[cfg(unix)]
        {
            if std::process::Command::new("git")
                .arg("--version")
                .output()
                .is_err()
            {
                return;
            }
            let fuera = tempfile::tempdir().unwrap();
            std::fs::write(fuera.path().join("secreto"), "s").unwrap();
            git_ok(r, &["init", "-q"]);
            std::os::unix::fs::symlink(fuera.path().join("secreto"), r.join("enlace")).unwrap();
            git_ok(r, &["add", "."]);
            git_ok(r, &["commit", "-q", "-m", "x"]);
            let e = show_head(r, "enlace").unwrap();
            assert!(!e.found, "un enlace simbólico no se sigue ni se expone");
            std::os::unix::fs::symlink(fuera.path(), r.join("dir")).unwrap();
            assert!(!show_head(r, "dir/secreto").unwrap().found);
        }
    }

    #[test]
    fn parsea_cabecera_y_tipos_de_registro() {
        let raw = b"# branch.oid abc\0# branch.head main\0# branch.upstream origin/main\0# branch.ab +3 -1\0\
1 M. N... 100644 100644 100644 a b a b.rs\0\
1 .M N... 100644 100644 100644 a b src/x.rs\0\
1 MM N... 100644 100644 100644 a b both.rs\0\
2 R. N... 100644 100644 100644 a b R100 nuevo.rs\0viejo.rs\0\
u UU N... 1 2 3 4 a b c conflicto con espacio.rs\0\
? sin seguimiento\nsalto.txt\0\
! ignorado.o\0";
        let i = parse_porcelain_v2(raw);
        assert_eq!(
            (i.branch.as_str(), i.upstream.as_deref(), i.ahead, i.behind),
            ("main", Some("origin/main"), 3, 1)
        );
        assert_eq!(
            (i.staged, i.modified, i.untracked, i.conflicted, i.total),
            (3, 2, 1, 1, 6)
        );
        assert!(!i.truncated);
        assert_eq!(
            i.files[0],
            GitFile {
                p: "a b.rs".into(),
                x: "M".into(),
                y: ".".into()
            }
        );
        assert_eq!(i.files[3].p, "nuevo.rs"); // el origen del renombrado no es un registro aparte
        assert_eq!(i.files[4].p, "conflicto con espacio.rs");
        assert_eq!(
            i.files[5],
            GitFile {
                p: "sin seguimiento\nsalto.txt".into(),
                x: "?".into(),
                y: "?".into()
            }
        );
        assert_eq!(
            i.ignored_dirs,
            vec!["ignorado.o".to_string()],
            "ignorados aparte: no cuentan en `total`"
        );
    }

    #[test]
    fn tope_de_ignorados_conserva_los_superficiales() {
        let mut raw = Vec::new();
        for i in 0..1500 {
            raw.extend_from_slice(format!("! src/m{i}/__pycache__/\0").as_bytes());
        }
        raw.extend_from_slice(b"! target/\0");
        let i = parse_porcelain_v2(&raw);
        assert_eq!(i.ignored_dirs.len(), IGNORED_MAX);
        assert_eq!(
            i.ignored_dirs[0], "target/",
            "la raíz no se pierde por el tope"
        );
    }

    #[test]
    fn ignorados_con_prefijo_y_carpetas() {
        let raw = b"! proj/target/\0! proj/a.log\0! otro/x/\0? proj/n.txt\0";
        let i = parse_porcelain_v2_in(raw, "proj/");
        assert_eq!(
            i.ignored_dirs,
            vec!["target/".to_string(), "a.log".to_string()]
        );
        assert_eq!((i.total, i.files.len()), (1, 1));
    }

    #[test]
    fn tope_de_rutas_con_truncado_y_contadores_completos() {
        let mut raw = b"# branch.head main\0".to_vec();
        for n in 0..5000 {
            raw.extend_from_slice(format!("? f{n}.txt\0").as_bytes());
        }
        let i = parse_porcelain_v2(&raw);
        assert_eq!(
            (i.files.len(), i.untracked, i.total, i.truncated),
            (2000, 5000, 5000, true)
        );
    }

    #[test]
    fn rama_suelta_sin_upstream_y_basura() {
        let i = parse_porcelain_v2(
            b"# branch.oid (initial)\0# branch.head (detached)\0\xff\xfe\0basura\0",
        );
        assert_eq!(
            (i.branch.as_str(), i.upstream, i.ahead, i.total),
            ("(detached)", None, 0, 0)
        );
        assert_eq!(parse_porcelain_v2(b""), GitInfo::default());
    }

    #[test]
    fn raiz_no_absoluta_o_inexistente() {
        assert!(matches!(
            status(Path::new("relativa")),
            Err(GitFail::BadRoot(_))
        ));
        assert!(matches!(
            status(Path::new("/no/existe/agm")),
            Err(GitFail::BadRoot(_))
        ));
        assert_eq!(GitFail::NoRepo.code(), "norepo");
    }

    #[test]
    fn prefijo_filtra_y_recorta_y_los_contadores_son_del_subdirectorio() {
        let raw = b"# branch.head main\0? proj/nuevo.txt\0? otro.txt\0\
1 .M N... 100644 100644 100644 a b proj/src/a.rs\0\
1 .M N... 100644 100644 100644 a b fuera.rs\0\
1 A. N... 100644 100644 100644 a b projeto/x.rs\0";
        let i = parse_porcelain_v2_in(raw, "proj/");
        assert_eq!((i.untracked, i.modified, i.staged, i.total), (1, 1, 0, 2));
        let p: Vec<&str> = i.files.iter().map(|f| f.p.as_str()).collect();
        assert_eq!(p, ["nuevo.txt", "src/a.rs"]);
        assert_eq!(parse_porcelain_v2_in(raw, "").total, 5);
    }

    #[test]
    fn proyecto_en_subdirectorio_de_un_repo_real() {
        let d = tempfile::tempdir().unwrap();
        let g = |args: &[&str], dir: &Path| {
            let o = Command::new("git")
                .args(args)
                .current_dir(dir)
                .env("GIT_AUTHOR_NAME", "d")
                .env("GIT_AUTHOR_EMAIL", "d@d")
                .env("GIT_COMMITTER_NAME", "d")
                .env("GIT_COMMITTER_EMAIL", "d@d")
                .output()
                .unwrap();
            assert!(o.status.success(), "{args:?}");
        };
        g(&["init", "-q"], d.path());
        std::fs::create_dir_all(d.path().join("proj/src")).unwrap();
        std::fs::write(d.path().join("proj/src/a.rs"), "1").unwrap();
        std::fs::write(d.path().join("fuera.rs"), "1").unwrap();
        g(&["add", "."], d.path());
        g(&["commit", "-q", "-m", "x"], d.path());
        std::fs::write(d.path().join("fuera.rs"), "2").unwrap();
        std::fs::write(d.path().join("proj/src/a.rs"), "2").unwrap();
        std::fs::write(d.path().join("proj/nuevo.txt"), "n").unwrap();
        let i = status(&d.path().join("proj")).unwrap();
        assert_eq!((i.modified, i.untracked, i.total), (1, 1, 2), "{i:?}");
        let mut p: Vec<&str> = i.files.iter().map(|f| f.p.as_str()).collect();
        p.sort();
        assert_eq!(p, ["nuevo.txt", "src/a.rs"]);
        // La raíz del repo sigue contando todo.
        assert_eq!(status(d.path()).unwrap().total, 3);
    }

    /// Story 62: `--ignored=matching` devuelve las carpetas/archivos ignorados (carpeta con `/` final, sin recorrerla) y no
    /// los cuenta como cambios.
    #[test]
    fn ignorados_de_un_repo_real() {
        let d = tempfile::tempdir().unwrap();
        let g = |args: &[&str]| {
            let o = Command::new("git")
                .args(args)
                .current_dir(d.path())
                .env("GIT_AUTHOR_NAME", "d")
                .env("GIT_AUTHOR_EMAIL", "d@d")
                .env("GIT_COMMITTER_NAME", "d")
                .env("GIT_COMMITTER_EMAIL", "d@d")
                .output()
                .unwrap();
            assert!(o.status.success(), "{args:?}");
        };
        g(&["init", "-q"]);
        std::fs::write(d.path().join(".gitignore"), "build/\n*.log\n").unwrap();
        std::fs::write(d.path().join("a.rs"), "1").unwrap();
        g(&["add", "."]);
        g(&["commit", "-q", "-m", "x"]);
        std::fs::create_dir_all(d.path().join("build/deep")).unwrap();
        std::fs::write(d.path().join("build/deep/o.bin"), "1").unwrap();
        std::fs::write(d.path().join("x.log"), "1").unwrap();
        std::fs::write(d.path().join("nuevo.txt"), "n").unwrap();
        let i = status(d.path()).unwrap();
        let mut ig = i.ignored_dirs.clone();
        ig.sort();
        assert_eq!(ig, ["build/", "x.log"], "{i:?}");
        assert_eq!(
            (i.total, i.untracked),
            (1, 1),
            "los ignorados no cuentan como cambios"
        );
    }

    fn g_in(dir: &Path, args: &[&str], date: Option<&str>) {
        let mut c = Command::new("git");
        c.args(args)
            .current_dir(dir)
            .env("GIT_AUTHOR_NAME", "d")
            .env("GIT_AUTHOR_EMAIL", "d@d")
            .env("GIT_COMMITTER_NAME", "d")
            .env("GIT_COMMITTER_EMAIL", "d@d");
        if let Some(d) = date {
            c.env("GIT_AUTHOR_DATE", d).env("GIT_COMMITTER_DATE", d);
        }
        let o = c.output().unwrap();
        assert!(
            o.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
    }

    /// Story 65: commits del día = posteriores a la medianoche que pasa la UI (zona local de la UI, no la del proceso).
    #[test]
    fn commits_del_dia_respetan_el_limite_dado_y_solo_dan_recuento_y_asuntos() {
        let d = tempfile::tempdir().unwrap();
        g_in(d.path(), &["init", "-q", "-b", "main"], None);
        // medianoche local ficticia UTC-5 del 2026-03-10 = 2026-03-10T05:00:00Z = 1773118800
        let midnight: u64 = 1_773_118_800;
        std::fs::write(d.path().join("a"), "1").unwrap();
        g_in(d.path(), &["add", "."], None);
        g_in(
            d.path(),
            &["commit", "-q", "-m", "ayer 23:59 local"],
            Some("2026-03-10T04:59:00+00:00"),
        );
        g_in(
            d.path(),
            &["commit", "-q", "--allow-empty", "-m", "hoy 00:01 local"],
            Some("2026-03-10T05:01:00+00:00"),
        );
        g_in(
            d.path(),
            &[
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                "fix: \"comillas\" y `tildes` $(no)",
            ],
            Some("2026-03-10T15:00:00+00:00"),
        );
        let w = work_repo(d.path(), midnight);
        assert_eq!(
            (w.state.as_str(), w.branch.as_str(), w.detached, w.commits),
            ("ok", "main", false, 2),
            "{w:?}"
        );
        assert_eq!(
            w.subjects,
            ["fix: \"comillas\" y `tildes` $(no)", "hoy 00:01 local"]
        );
        // un limite una hora mas tarde deja solo el ultimo; uno anterior los incluye a los tres
        assert_eq!(work_repo(d.path(), midnight + 3600 * 2).commits, 1);
        assert_eq!(work_repo(d.path(), midnight - 3600).commits, 3);
        // HEAD desacoplado: el hash corto va como rama
        g_in(d.path(), &["checkout", "-q", "--detach"], None);
        let w = work_repo(d.path(), midnight);
        assert!(
            w.detached && w.branch.len() >= 7 && w.state == "ok",
            "{w:?}"
        );
    }

    #[test]
    fn commits_del_dia_degradan_sin_repo_sin_commits_y_con_rutas_hostiles() {
        let d = tempfile::tempdir().unwrap();
        // carpeta sin .git (tempdir bajo /tmp: no hay repo padre)
        let plain = d.path().join("sin git");
        std::fs::create_dir_all(&plain).unwrap();
        assert_eq!(work_repo(&plain, 0).state, "norepo");
        assert_eq!(work_repo(&d.path().join("no existe"), 0).state, "noroot");
        assert_eq!(work_repo(Path::new("relativa"), 0).state, "noroot");
        assert_eq!(
            work_repo_with(&plain, "git-que-no-existe-agm", GIT_TIMEOUT, 0).state,
            "nogit"
        );
        // repo sin commits: rama conocida, 0 commits, sin error
        let hostile = d.path().join("-x 'y\"z;$(id)\n");
        std::fs::create_dir_all(&hostile).unwrap();
        g_in(&hostile, &["init", "-q", "-b", "main"], None);
        let w = work_repo(&hostile, 0);
        assert_eq!(
            (w.state.as_str(), w.branch.as_str(), w.commits),
            ("ok", "main", 0),
            "{w:?}"
        );
        g_in(
            &hostile,
            &["commit", "-q", "--allow-empty", "-m", "uno"],
            None,
        );
        let w = work_repo(&hostile, 0);
        assert_eq!((w.state.as_str(), w.commits), ("ok", 1), "{w:?}");
        assert!(!d.path().join("pwned").exists());
    }
}
