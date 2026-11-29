//! Story 81 (v1.5, FR-65/70, architecture §13.3, S183/S184/S192–S194, R51/R52/R56): resolvedor de existencia de las rutas que
//! se reconocen en la terminal. Sin GPUI y sin E/S en el hilo de quien lo llama: [`LinkResolver::lookup`] solo mira la caché
//! y devuelve [`Verdict::Pending`] si falta algo; [`LinkResolver::submit`] lanza (o encola) el trabajo de fondo.
//!
//! - **Un trabajo en vuelo + el último en cola** por panel (FR-70 AC4). El trabajo pide el cwd del panel si hace falta
//!   (`cwd`, caché de 5 s, invalidable) y luego UN lote `STAT` (≤ 64 rutas). Cada trabajo lleva un `seq`: un resultado con `seq`
//!   viejo solo calienta la caché y no avisa al llamante.
//! - **Caché por ruta** (TTL 10 s si existe, 3 s si no; ≤ 256 entradas, se vacía al llenarse).
//! - **Prioridad** = orden de las variantes (FR-65 AC3: gana el cwd del panel, luego la raíz del proyecto). Un candidato de menor
//!   prioridad nunca se adelanta a uno de mayor que aún no se sabe (`Pending`).
//! - **Fallbacks** ([`Backend`]): helper nuevo (`STAT_REQ`), helper antiguo sin `stat` (`READ_FILE{max: 0}` en serie, ≤ 4
//!   candidatos, aviso único en el log) y sin helper (`std::fs::metadata` en un hilo con tope de 2 s).
//!
//! Adaptador para la 82: de cada `termlink::Resolved` se hace una [`Variant`] (`Abs` si ya es absoluta; `Home` con la parte tras
//! `~/`; `Cwd`/`Root` con la relativa) en el orden de prioridad de `variants`.
use crate::tmuxscroll::CwdFn;
use crate::tree::{HelperPool, TmuxFail};
use agm_proto::{StatItem, STAT_DIR, STAT_FILE, STAT_MAX_PATHS, STAT_NONE, STAT_TIMEOUT_MS};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// TTL de una ruta que existe.
pub const TTL_EXISTS: Duration = Duration::from_secs(10);
/// TTL de una ruta que no existe (corto: puede crearse enseguida).
pub const TTL_MISSING: Duration = Duration::from_secs(3);
/// TTL del cwd del panel (R51).
pub const TTL_CWD: Duration = Duration::from_secs(5);
/// Entradas máximas de la caché; al llenarse se vacía.
pub const CACHE_MAX: usize = 256;
/// Candidatos máximos con un helper antiguo (`READ_FILE{max: 0}` en serie).
pub const LEGACY_MAX: usize = 4;

/// Tipo de lo que existe en una ruta.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    File,
    Dir,
    /// FIFO, dispositivo, socket.
    Other,
}

/// Cómo se ancla [`Variant::path`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    /// Ya es una ruta POSIX absoluta.
    Abs,
    /// Relativa a `$HOME` (lo que sigue a `~/`).
    Home,
    /// Relativa al cwd del panel.
    Cwd,
    /// Relativa a la raíz del proyecto.
    Root,
}

/// Una ruta candidata; el orden de la lista es la prioridad.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Variant {
    pub anchor: Anchor,
    pub path: String,
}

impl Variant {
    pub fn new(anchor: Anchor, path: impl Into<String>) -> Self {
        Variant {
            anchor,
            path: path.into(),
        }
    }
}

/// Respuesta síncrona de [`LinkResolver::lookup`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Existe `variants[idx]` y es de tipo `Kind` (la de mayor prioridad que existe).
    Known(Kind, usize),
    /// Falta saber algo: llamar a `submit` (la 82 repinta al recibir «resultado listo»).
    Pending,
    /// Ninguna existe: sin subrayado ni acción.
    Unknown,
}

/// Origen de los datos del trabajo de fondo. Todo es bloqueante: se llama siempre desde el hilo del trabajo.
pub trait Backend: Send + Sync + 'static {
    /// `(pane_current_path, $HOME)` del panel (`home` vacío = sin `~`); `None` = solo la raíz del proyecto.
    fn cwd(&self) -> Option<(String, String)>;
    /// Tipo de cada ruta (POSIX absoluta), en orden; `None` = no existe. Puede devolver MENOS elementos que rutas (las que
    /// faltan cuentan como «no existe», p. ej. con un helper antiguo solo se comprueban los primeros candidatos).
    fn stat(&self, paths: &[String]) -> Result<Vec<Option<Kind>>, String>;
}

fn kind_of(i: &StatItem) -> Option<Kind> {
    match i.k {
        STAT_NONE => None,
        STAT_FILE => Some(Kind::File),
        STAT_DIR => Some(Kind::Dir),
        _ => Some(Kind::Other),
    }
}

/// Resultado de comprobar UNA ruta con `READ_FILE{max: 0}` (helper antiguo).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Probe {
    /// Lectura correcta: archivo.
    Ok,
    /// `noent`: no existe.
    NoEnt,
    /// `io`: existe pero no es un archivo legible (carpeta, FIFO…).
    Io,
}

/// Respaldo para un helper sin `stat`: en serie y como mucho [`LEGACY_MAX`] candidatos, en orden de prioridad; se detiene
/// en el primero que existe (los demás no pueden ganarle). `noent` → no existe; `io` → carpeta; OK → archivo.
pub fn legacy_stat(
    paths: &[String],
    mut probe: impl FnMut(&str) -> Result<Probe, String>,
) -> Result<Vec<Option<Kind>>, String> {
    let mut v = Vec::new();
    for p in paths.iter().take(LEGACY_MAX) {
        let k = match probe(p)? {
            Probe::Ok => Some(Kind::File),
            Probe::NoEnt => None,
            Probe::Io => Some(Kind::Dir),
        };
        v.push(k);
        if k.is_some() {
            break;
        }
    }
    Ok(v)
}

/// Producción con WSL: helper compartido de la distro (`stat`/`Cwd`) y, si es antiguo, `READ_FILE{max: 0}`.
pub struct HelperBackend {
    pool: Arc<HelperPool>,
    distro: String,
    cwd: Option<CwdFn>,
    warned: AtomicBool,
}

impl HelperBackend {
    /// `cwd` = `ScrollRoute::cwd_for_session(sesión)`; `None` (terminal sin tmux) = solo la raíz del proyecto.
    pub fn new(pool: Arc<HelperPool>, distro: &str, cwd: Option<CwdFn>) -> Self {
        HelperBackend {
            pool,
            distro: distro.into(),
            cwd,
            warned: false.into(),
        }
    }
}

impl Backend for HelperBackend {
    fn cwd(&self) -> Option<(String, String)> {
        self.cwd.as_ref().and_then(|f| f())
    }
    fn stat(&self, paths: &[String]) -> Result<Vec<Option<Kind>>, String> {
        match self.pool.stat(&self.distro, paths) {
            Ok(items) => Ok(items.iter().map(kind_of).collect()),
            Err(TmuxFail::Old(m)) => {
                if !self.warned.swap(true, Ordering::SeqCst) {
                    eprintln!("agm: {m}; los enlaces de ruta usan el método lento (≤ {LEGACY_MAX} candidatos)");
                }
                legacy_stat(paths, |p| {
                    match self.pool.read_file_code(&self.distro, p, 0) {
                        Ok(_) => Ok(Probe::Ok),
                        Err((Some(c), _)) if c == agm_proto::CODE_NOENT => Ok(Probe::NoEnt),
                        Err((Some(c), _)) if c == agm_proto::CODE_IO => Ok(Probe::Io),
                        Err((_, m)) => Err(m),
                    }
                })
            }
            Err(TmuxFail::Down(m) | TmuxFail::Remote(_, m)) => Err(m),
        }
    }
}

/// Sin helper (proyecto en Windows sin WSL): `std::fs::metadata` sobre la ruta convertida, con tope de 2 s por lote (un UNC o
/// una unidad de red colgados no bloquean al resolvedor; el hilo colgado se abandona).
pub struct LocalBackend {
    to_native: Arc<dyn Fn(&str) -> std::path::PathBuf + Send + Sync>,
    timeout: Duration,
}

impl LocalBackend {
    /// `to_native`: ruta POSIX → ruta del sistema local.
    pub fn new(to_native: impl Fn(&str) -> std::path::PathBuf + Send + Sync + 'static) -> Self {
        LocalBackend {
            to_native: Arc::new(to_native),
            timeout: Duration::from_millis(STAT_TIMEOUT_MS),
        }
    }
    /// Windows: `/mnt/c/x` → `C:\x`, otras rutas POSIX → `\\wsl.localhost\<distro>\…` (`model::to_windows`).
    pub fn windows(distro: &str) -> Self {
        let d = distro.to_string();
        Self::new(move |p| std::path::PathBuf::from(crate::model::to_windows(p, &d)))
    }
    pub fn with_timeout(mut self, t: Duration) -> Self {
        self.timeout = t;
        self
    }
}

impl Backend for LocalBackend {
    fn cwd(&self) -> Option<(String, String)> {
        None
    }
    fn stat(&self, paths: &[String]) -> Result<Vec<Option<Kind>>, String> {
        // QA81: los hilos de E/S colgados (UNC caído) no se pueden cancelar; se acotan a `LOCAL_MAX_INFLIGHT` en todo el proceso.
        if LOCAL_INFLIGHT.fetch_add(1, Ordering::SeqCst) >= LOCAL_MAX_INFLIGHT {
            LOCAL_INFLIGHT.fetch_sub(1, Ordering::SeqCst);
            return Err("demasiadas comprobaciones locales colgadas".into());
        }
        let (f, ps) = (self.to_native.clone(), paths.to_vec());
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            struct Plaza;
            impl Drop for Plaza {
                fn drop(&mut self) {
                    LOCAL_INFLIGHT.fetch_sub(1, Ordering::SeqCst);
                }
            }
            let _plaza = Plaza;
            let r: Vec<Option<Kind>> = ps
                .iter()
                .map(|p| {
                    std::fs::metadata(f(p)).ok().map(|m| {
                        let t = m.file_type();
                        if t.is_dir() {
                            Kind::Dir
                        } else if t.is_file() {
                            Kind::File
                        } else {
                            Kind::Other
                        }
                    })
                })
                .collect();
            let _ = tx.send(r);
        });
        rx.recv_timeout(self.timeout).map_err(|_| {
            format!(
                "el sistema de archivos no respondió en {} ms",
                self.timeout.as_millis()
            )
        })
    }
}

/// Hilos de `fs::metadata` vivos (incluidos los colgados) de [`LocalBackend`], en todo el proceso.
static LOCAL_INFLIGHT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
const LOCAL_MAX_INFLIGHT: usize = 4;

type Ready = Arc<dyn Fn(u64) + Send + Sync>;

#[derive(Default)]
struct Inner {
    cache: HashMap<String, (Option<Kind>, Instant)>,
    /// `Some((cwd, cuándo))`; `cwd = None` = se consultó y no hay (solo raíz).
    cwd: Option<(Option<(String, String)>, Instant)>,
    /// Último `seq` pedido por `submit`.
    latest: u64,
    /// Trabajo en vuelo: su `seq` y sus variantes.
    inflight: Option<(u64, Vec<Variant>)>,
    /// El último pedido mientras había uno en vuelo.
    queued: Option<(u64, Vec<Variant>)>,
}

impl Inner {
    fn cwd_fresh(&self, now: Instant) -> Option<&Option<(String, String)>> {
        self.cwd
            .as_ref()
            .filter(|(_, t)| now.saturating_duration_since(*t) < TTL_CWD)
            .map(|(c, _)| c)
    }
    fn cached(&self, path: &str, now: Instant) -> Option<Option<Kind>> {
        let (k, t) = self.cache.get(path)?;
        let ttl = if k.is_some() { TTL_EXISTS } else { TTL_MISSING };
        (now.saturating_duration_since(*t) < ttl).then_some(*k)
    }
    fn put(&mut self, path: String, k: Option<Kind>, now: Instant) {
        if self.cache.len() >= CACHE_MAX && !self.cache.contains_key(&path) {
            self.cache.clear();
        }
        self.cache.insert(path, (k, now));
    }
}

/// Qué ruta concreta sale de una variante con el cwd conocido.
enum Conc {
    Path(String),
    /// Hace falta el cwd (no consultado o caducado).
    NeedCwd,
    /// No aplica (sin cwd, sin `$HOME`).
    Skip,
}

fn join(base: &str, rel: &str) -> String {
    norm(&format!("{base}/{rel}"))
}

/// Normalización léxica de una ruta absoluta POSIX: sin `//`, `.`, `..` (por encima de la raíz se queda en la raíz).
fn norm(p: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for c in p.split('/').filter(|c| !c.is_empty() && *c != ".") {
        if c == ".." {
            parts.pop();
        } else {
            parts.push(c);
        }
    }
    format!("/{}", parts.join("/"))
}

fn concretize(v: &Variant, cwd: Option<&Option<(String, String)>>, root: &str) -> Conc {
    match v.anchor {
        Anchor::Abs if v.path.starts_with('/') => Conc::Path(norm(&v.path)),
        Anchor::Abs => Conc::Skip,
        Anchor::Root => Conc::Path(join(root, &v.path)),
        Anchor::Cwd | Anchor::Home => match cwd {
            None => Conc::NeedCwd,
            Some(None) => Conc::Skip,
            Some(Some((c, h))) => {
                let base = if v.anchor == Anchor::Cwd { c } else { h };
                if base.is_empty() {
                    Conc::Skip
                } else {
                    Conc::Path(join(base, &v.path))
                }
            }
        },
    }
}

/// Resolvedor por panel. Clonar comparte el estado (caché, cwd, cola).
#[derive(Clone)]
pub struct LinkResolver {
    inner: Arc<Mutex<Inner>>,
    backend: Arc<dyn Backend>,
    root: Arc<str>,
    ready: Ready,
}

impl LinkResolver {
    /// `root`: raíz del proyecto (POSIX absoluta). `ready(seq)` se llama DESDE EL HILO DE FONDO cuando un trabajo vigente
    /// (su `seq` es el último pedido) deja resultados en la caché; la 82 lo usa para hacer `cx.spawn` y repintar.
    pub fn new(
        backend: Arc<dyn Backend>,
        root: &str,
        ready: impl Fn(u64) + Send + Sync + 'static,
    ) -> Self {
        LinkResolver {
            inner: Arc::new(Mutex::new(Inner::default())),
            backend,
            root: norm(root).into(),
            ready: Arc::new(ready),
        }
    }

    /// Descarta el cwd cacheado (la 82 lo llama al pulsar Intro en el panel: el cwd puede haber cambiado).
    pub fn invalidate_cwd(&self) {
        self.inner.lock().unwrap().cwd = None;
    }

    /// Story 82: la ruta POSIX absoluta concreta de `v` con el cwd cacheado (la que `lookup` comprobó). `None` si no aplica.
    pub fn path_of(&self, v: &Variant) -> Option<String> {
        let g = self.inner.lock().unwrap();
        match concretize(v, g.cwd_fresh(Instant::now()), &self.root) {
            Conc::Path(p) => Some(p),
            _ => None,
        }
    }

    /// Veredicto con lo que hay en caché. NUNCA hace E/S ni espera.
    pub fn lookup(&self, variants: &[Variant]) -> Verdict {
        self.lookup_at(variants, Instant::now())
    }

    pub fn lookup_at(&self, variants: &[Variant], now: Instant) -> Verdict {
        let g = self.inner.lock().unwrap();
        let cwd = g.cwd_fresh(now);
        for (i, v) in variants.iter().enumerate() {
            match concretize(v, cwd, &self.root) {
                Conc::Skip => {}
                Conc::NeedCwd => return Verdict::Pending,
                Conc::Path(p) => match g.cached(&p, now) {
                    None => return Verdict::Pending,
                    Some(None) => {}
                    Some(Some(k)) => return Verdict::Known(k, i),
                },
            }
        }
        Verdict::Unknown
    }

    /// `lookup` y, si es `Pending`, `submit`. Devuelve el veredicto y el `seq` del trabajo pedido.
    pub fn check(&self, variants: &[Variant]) -> (Verdict, Option<u64>) {
        let v = self.lookup(variants);
        let seq = (v == Verdict::Pending).then(|| self.submit(variants));
        (v, seq)
    }

    /// Pide el trabajo de fondo para `variants` y devuelve su `seq`. Un solo trabajo en vuelo por panel + el último en cola: si
    /// ya hay uno en vuelo, este lo sustituye en la cola. Repetir la misma petición no hace nada (el puntero se mueve y se
    /// vuelve a preguntar por la misma ruta).
    pub fn submit(&self, variants: &[Variant]) -> u64 {
        let mut g = self.inner.lock().unwrap();
        if let Some((s, v)) = g.queued.as_ref().or(g.inflight.as_ref()) {
            if v == variants && *s == g.latest {
                return *s;
            }
        }
        g.latest += 1;
        let seq = g.latest;
        if g.inflight.is_some() {
            g.queued = Some((seq, variants.to_vec()));
        } else {
            g.inflight = Some((seq, variants.to_vec()));
            drop(g);
            let me = self.clone();
            std::thread::spawn(move || me.run());
        }
        seq
    }

    /// ¿Hay un trabajo en vuelo? (tests y diagnóstico)
    pub fn busy(&self) -> bool {
        self.inner.lock().unwrap().inflight.is_some()
    }

    /// Bucle del hilo de fondo: ejecuta el trabajo en vuelo y, mientras haya uno en cola, el siguiente.
    fn run(&self) {
        loop {
            let (seq, variants) = match self.inner.lock().unwrap().inflight.clone() {
                Some(j) => j,
                None => return,
            };
            // 1. cwd, si alguna variante lo necesita y no está fresco
            let needs_cwd = variants
                .iter()
                .any(|v| matches!(v.anchor, Anchor::Cwd | Anchor::Home));
            if needs_cwd
                && self
                    .inner
                    .lock()
                    .unwrap()
                    .cwd_fresh(Instant::now())
                    .is_none()
            {
                let c = self.backend.cwd();
                self.inner.lock().unwrap().cwd = Some((c, Instant::now()));
            }
            // 2. lote de rutas aún sin veredicto fresco (sin duplicados, ≤ 64, en orden de prioridad)
            let todo: Vec<String> = {
                let g = self.inner.lock().unwrap();
                let now = Instant::now();
                let cwd = g.cwd_fresh(now);
                let mut v: Vec<String> = Vec::new();
                for var in &variants {
                    if let Conc::Path(p) = concretize(var, cwd, &self.root) {
                        if g.cached(&p, now).is_none()
                            && !v.contains(&p)
                            && v.len() < STAT_MAX_PATHS
                        {
                            v.push(p);
                        }
                    }
                }
                v
            };
            // 3. un único lote; el resultado SIEMPRE calienta la caché
            if !todo.is_empty() {
                let r = self.backend.stat(&todo);
                let now = Instant::now();
                let mut g = self.inner.lock().unwrap();
                match r {
                    Ok(kinds) => {
                        for (i, p) in todo.into_iter().enumerate() {
                            g.put(p, kinds.get(i).copied().flatten(), now);
                        }
                    }
                    // Fallo del backend (helper caído, tope): «no existe» con el TTL corto; no se queda en `Pending`.
                    Err(_) => {
                        for p in todo {
                            g.put(p, None, now);
                        }
                    }
                }
            }
            // 4. entrega solo si sigue vigente; si hay uno en cola, el siguiente
            let (deliver, next) = {
                let mut g = self.inner.lock().unwrap();
                let deliver = seq == g.latest;
                g.inflight = g.queued.take();
                (deliver, g.inflight.is_some())
            };
            if deliver {
                (self.ready)(seq);
            }
            if !next {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::sync::mpsc::{channel, Receiver, Sender};

    /// Sistema de archivos falso con retardo, contadores y una compuerta opcional.
    #[derive(Default)]
    struct Fake {
        files: Mutex<HashMap<String, Kind>>,
        cwd: Mutex<Option<(String, String)>>,
        delay: Duration,
        stats: Mutex<Vec<Vec<String>>>,
        cwds: AtomicUsize,
        gate: Mutex<Option<Receiver<()>>>,
    }
    impl Fake {
        fn with(files: &[(&str, Kind)]) -> Arc<Fake> {
            let f = Fake::default();
            f.files
                .lock()
                .unwrap()
                .extend(files.iter().map(|(p, k)| (p.to_string(), *k)));
            Arc::new(f)
        }
        fn stat_calls(&self) -> usize {
            self.stats.lock().unwrap().len()
        }
    }
    impl Backend for Fake {
        fn cwd(&self) -> Option<(String, String)> {
            self.cwds.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(self.delay);
            self.cwd.lock().unwrap().clone()
        }
        fn stat(&self, paths: &[String]) -> Result<Vec<Option<Kind>>, String> {
            self.stats.lock().unwrap().push(paths.to_vec());
            if let Some(g) = self.gate.lock().unwrap().as_ref() {
                let _ = g.recv_timeout(Duration::from_secs(5));
            }
            std::thread::sleep(self.delay);
            let f = self.files.lock().unwrap();
            Ok(paths.iter().map(|p| f.get(p).copied()).collect())
        }
    }
    impl Backend for Arc<Fake> {
        fn cwd(&self) -> Option<(String, String)> {
            (**self).cwd()
        }
        fn stat(&self, paths: &[String]) -> Result<Vec<Option<Kind>>, String> {
            (**self).stat(paths)
        }
    }

    fn resolver(f: &Arc<Fake>) -> (LinkResolver, Receiver<u64>) {
        let (tx, rx) = channel();
        let tx = Mutex::new(tx);
        (
            LinkResolver::new(Arc::new(f.clone()), "/p", move |s| {
                tx.lock().unwrap().send(s).unwrap()
            }),
            rx,
        )
    }
    fn wait(rx: &Receiver<u64>) -> u64 {
        rx.recv_timeout(Duration::from_secs(5))
            .expect("resultado listo")
    }
    fn rel(cwd: &str, root: &str) -> Vec<Variant> {
        vec![
            Variant::new(Anchor::Cwd, cwd),
            Variant::new(Anchor::Root, root),
        ]
    }

    /// Story 82: `path_of` da la ruta concreta que `lookup` comprobó (cwd cacheado), y `None` si no aplica.
    #[test]
    fn path_of_da_la_ruta_concreta() {
        let f = Fake::with(&[("/w/q/a.rs", Kind::File)]);
        *f.cwd.lock().unwrap() = Some(("/w/q".into(), "/home/u".into()));
        let (r, rx) = resolver(&f);
        let v = rel("a.rs", "src/a.rs");
        assert_eq!(r.path_of(&v[0]), None, "sin cwd consultado aún");
        assert_eq!(r.path_of(&v[1]).as_deref(), Some("/p/src/a.rs"));
        r.submit(&v);
        wait(&rx);
        assert_eq!(r.path_of(&v[0]).as_deref(), Some("/w/q/a.rs"));
        assert_eq!(
            r.path_of(&Variant::new(Anchor::Home, "x/y.rs")).as_deref(),
            Some("/home/u/x/y.rs")
        );
        assert_eq!(
            r.path_of(&Variant::new(Anchor::Abs, "/a/../b")).as_deref(),
            Some("/b")
        );
    }

    /// FR-65 AC3: existe en el cwd del panel y en la raíz → gana el cwd. Solo en la raíz → la raíz.
    #[test]
    fn gana_el_cwd_y_luego_la_raiz() {
        let f = Fake::with(&[("/w/q/a.rs", Kind::File), ("/p/src/a.rs", Kind::File)]);
        *f.cwd.lock().unwrap() = Some(("/w/q".into(), "/home/u".into()));
        let (r, rx) = resolver(&f);
        let v = rel("a.rs", "src/a.rs");
        assert_eq!(r.lookup(&v), Verdict::Pending);
        r.submit(&v);
        wait(&rx);
        assert_eq!(r.lookup(&v), Verdict::Known(Kind::File, 0));
        // la misma raíz sin el archivo en el cwd
        let v = rel("b.rs", "src/a.rs");
        assert_eq!(r.check(&v).0, Verdict::Pending);
        wait(&rx);
        assert_eq!(r.lookup(&v), Verdict::Known(Kind::File, 1));
        assert_eq!(f.cwds.load(Ordering::SeqCst), 1, "el cwd se cachea (5 s)");
    }

    /// FR-65 AC2: inexistente → Unknown; carpeta → Known(Dir) (no se marca como archivo); `..` y `.` se normalizan.
    #[test]
    fn inexistente_carpeta_y_normalizacion() {
        let f = Fake::with(&[
            ("/p/src", Kind::Dir),
            ("/etc/hosts", Kind::File),
            ("/tmp/p", Kind::Other),
        ]);
        let (r, rx) = resolver(&f);
        let v = vec![
            Variant::new(Anchor::Root, "nada.rs"),
            Variant::new(Anchor::Root, "./x/../src"),
            Variant::new(Anchor::Abs, "/etc/./hosts"),
        ];
        assert_eq!(r.check(&v).0, Verdict::Pending);
        wait(&rx);
        assert_eq!(r.lookup(&v), Verdict::Known(Kind::Dir, 1));
        assert_eq!(r.lookup(&v[..1]), Verdict::Unknown);
        assert_eq!(r.lookup(&v[2..]), Verdict::Known(Kind::File, 0));
        let o = [Variant::new(Anchor::Abs, "/tmp/p")];
        r.check(&o);
        wait(&rx);
        assert_eq!(r.lookup(&o), Verdict::Known(Kind::Other, 0));
        // una Abs que no es absoluta no se consulta
        assert_eq!(
            r.lookup(&[Variant::new(Anchor::Abs, "rel")]),
            Verdict::Unknown
        );
    }

    /// `~`: la parte tras `~/` se ancla en `$HOME` del helper; sin `$HOME` (modo degradado) no aplica.
    #[test]
    fn home_y_sin_cwd_solo_raiz() {
        let f = Fake::with(&[("/home/u/n.txt", Kind::File), ("/p/n.txt", Kind::File)]);
        *f.cwd.lock().unwrap() = Some(("/w".into(), "/home/u".into()));
        let (r, rx) = resolver(&f);
        let v = vec![Variant::new(Anchor::Home, "n.txt")];
        r.check(&v);
        wait(&rx);
        assert_eq!(r.lookup(&v), Verdict::Known(Kind::File, 0));
        // sin cwd (R56: helper sin Cwd o sin tmux): Cwd/Home se saltan y se usa la raíz
        let f = Fake::with(&[("/p/n.txt", Kind::File)]);
        let (r, rx) = resolver(&f);
        let v = vec![
            Variant::new(Anchor::Cwd, "n.txt"),
            Variant::new(Anchor::Home, "n.txt"),
            Variant::new(Anchor::Root, "n.txt"),
        ];
        r.check(&v);
        wait(&rx);
        assert_eq!(r.lookup(&v), Verdict::Known(Kind::File, 2));
        // cwd sin home (degradado por wsl.exe)
        let f = Fake::with(&[]);
        *f.cwd.lock().unwrap() = Some(("/w".into(), String::new()));
        let (r, rx) = resolver(&f);
        let v = vec![Variant::new(Anchor::Home, "n.txt")];
        r.check(&v);
        wait(&rx);
        assert_eq!(r.lookup(&v), Verdict::Unknown);
        assert_eq!(f.stat_calls(), 0, "sin candidatos no hay E/S");
    }

    /// Un candidato de menor prioridad nunca se adelanta a uno de mayor que aún no se sabe.
    #[test]
    fn prioridad_no_se_adelanta() {
        let f = Fake::with(&[("/p/b", Kind::File), ("/a", Kind::File)]);
        let (r, rx) = resolver(&f);
        r.check(&[Variant::new(Anchor::Root, "b")]);
        wait(&rx);
        let v = vec![
            Variant::new(Anchor::Abs, "/a"),
            Variant::new(Anchor::Root, "b"),
        ];
        assert_eq!(
            r.lookup(&v),
            Verdict::Pending,
            "falta /a: no se devuelve la segunda"
        );
        r.check(&v);
        wait(&rx);
        assert_eq!(r.lookup(&v), Verdict::Known(Kind::File, 0));
    }

    /// FR-65 AC6 / R52: con un helper lento (2 s) `lookup` y `submit` vuelven al instante; luego llega el aviso.
    #[test]
    fn helper_lento_no_bloquea_al_llamante() {
        let f = Fake {
            delay: Duration::from_secs(2),
            ..Default::default()
        };
        f.files.lock().unwrap().insert("/p/a.rs".into(), Kind::File);
        let f = Arc::new(f);
        let (r, rx) = resolver(&f);
        let v = [Variant::new(Anchor::Root, "a.rs")];
        let t0 = Instant::now();
        assert_eq!(r.lookup(&v), Verdict::Pending);
        r.submit(&v);
        assert_eq!(r.lookup(&v), Verdict::Pending);
        assert!(
            t0.elapsed() < Duration::from_millis(100),
            "{:?}",
            t0.elapsed()
        );
        assert!(rx.try_recv().is_err());
        wait(&rx);
        assert!(t0.elapsed() >= Duration::from_secs(2));
        assert_eq!(r.lookup(&v), Verdict::Known(Kind::File, 0));
    }

    /// FR-70 AC4 y `seq`: con un trabajo bloqueado, lo nuevo sustituye a lo encolado; el viejo solo calienta la caché.
    #[test]
    fn un_trabajo_en_vuelo_y_el_ultimo_en_cola_con_seq() {
        let f = Fake::with(&[
            ("/p/a", Kind::File),
            ("/p/b", Kind::File),
            ("/p/c", Kind::File),
        ]);
        let (gate_tx, gate_rx): (Sender<()>, Receiver<()>) = channel();
        *f.gate.lock().unwrap() = Some(gate_rx);
        let (r, rx) = resolver(&f);
        let q = |n: &str| vec![Variant::new(Anchor::Root, n)];
        let sa = r.submit(&q("a"));
        while f.stat_calls() == 0 {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(r.submit(&q("a")), sa, "la misma petición no se repite");
        let sb = r.submit(&q("b"));
        assert_eq!(r.submit(&q("b")), sb);
        let sc = r.submit(&q("c")); // sustituye a `b` en la cola
        assert!(sa < sb && sb < sc);
        gate_tx.send(()).unwrap(); // libera `a`; luego `c` (la cola) pasa sin compuerta
        gate_tx.send(()).unwrap();
        assert_eq!(wait(&rx), sc, "solo se avisa del trabajo vigente");
        assert!(
            rx.recv_timeout(Duration::from_millis(300)).is_err(),
            "el viejo no avisa"
        );
        assert_eq!(f.stat_calls(), 2, "a y c; b se descartó");
        // el viejo calentó la caché sin entregarse
        assert_eq!(r.lookup(&q("a")), Verdict::Known(Kind::File, 0));
        assert_eq!(r.lookup(&q("c")), Verdict::Known(Kind::File, 0));
        assert_eq!(r.lookup(&q("b")), Verdict::Pending);
        assert!(!r.busy());
    }

    /// TTL 10 s (existe) / 3 s (no existe); cwd 5 s; `invalidate_cwd`.
    #[test]
    fn ttl_de_cache_y_cwd() {
        let f = Fake::with(&[("/w/a", Kind::File)]);
        *f.cwd.lock().unwrap() = Some(("/w".into(), "/h".into()));
        let (r, rx) = resolver(&f);
        let v = [
            Variant::new(Anchor::Cwd, "a"),
            Variant::new(Anchor::Root, "z"),
        ];
        r.check(&v);
        wait(&rx);
        let t = Instant::now();
        assert_eq!(r.lookup_at(&v, t), Verdict::Known(Kind::File, 0));
        assert_eq!(
            r.lookup_at(&v, t + Duration::from_secs(4)),
            Verdict::Known(Kind::File, 0)
        );
        // cwd caducado (> 5 s): hay que renovarlo aunque la caché de /w/a siga viva
        assert_eq!(
            r.lookup_at(&v, t + Duration::from_secs(6)),
            Verdict::Pending
        );
        // solo Root: «no existe» caduca a los 3 s, «existe» a los 10 s
        let z = [Variant::new(Anchor::Root, "z")];
        assert_eq!(
            r.lookup_at(&z, t + Duration::from_secs(2)),
            Verdict::Unknown
        );
        assert_eq!(
            r.lookup_at(&z, t + Duration::from_secs(4)),
            Verdict::Pending
        );
        let a = [Variant::new(Anchor::Abs, "/w/a")];
        assert_eq!(
            r.lookup_at(&a, t + Duration::from_secs(9)),
            Verdict::Known(Kind::File, 0)
        );
        assert_eq!(
            r.lookup_at(&a, t + Duration::from_secs(11)),
            Verdict::Pending
        );
        // invalidate_cwd: la siguiente consulta con cwd vuelve a Pending y el trabajo vuelve a pedir el cwd
        assert_eq!(r.lookup(&v), Verdict::Known(Kind::File, 0));
        r.invalidate_cwd();
        assert_eq!(r.lookup(&v), Verdict::Pending);
        r.submit(&v);
        wait(&rx);
        assert_eq!(f.cwds.load(Ordering::SeqCst), 2);
        assert_eq!(r.lookup(&v), Verdict::Known(Kind::File, 0));
    }

    /// ≤ 256 entradas: al llenarse se vacía (la entrada nueva queda).
    #[test]
    fn cache_acotada_a_256() {
        let f = Fake::with(&[]);
        let (r, rx) = resolver(&f);
        for i in 0..CACHE_MAX {
            r.inner
                .lock()
                .unwrap()
                .put(format!("/x/{i}"), None, Instant::now());
        }
        assert_eq!(r.inner.lock().unwrap().cache.len(), CACHE_MAX);
        let v = [Variant::new(Anchor::Abs, "/nuevo")];
        r.check(&v);
        wait(&rx);
        let g = r.inner.lock().unwrap();
        assert_eq!(g.cache.len(), 1, "se vació al llenarse");
        assert!(g.cache.contains_key("/nuevo"));
        drop(g);
        for i in 0..1000 {
            r.inner
                .lock()
                .unwrap()
                .put(format!("/y/{i}"), None, Instant::now());
            assert!(r.inner.lock().unwrap().cache.len() <= CACHE_MAX);
        }
    }

    /// Un lote ≤ 64 rutas, sin duplicados (cwd == raíz).
    #[test]
    fn lote_unico_sin_duplicados() {
        let f = Fake::with(&[]);
        *f.cwd.lock().unwrap() = Some(("/p".into(), "/h".into()));
        let (r, rx) = resolver(&f);
        let v = rel("a", "a");
        r.check(&v);
        wait(&rx);
        assert_eq!(
            f.stats.lock().unwrap().as_slice(),
            [vec!["/p/a".to_string()]]
        );
        let muchas: Vec<Variant> = (0..100)
            .map(|i| Variant::new(Anchor::Abs, format!("/m/{i}")))
            .collect();
        r.check(&muchas);
        wait(&rx);
        assert_eq!(f.stats.lock().unwrap()[1].len(), STAT_MAX_PATHS);
    }

    /// Un fallo del backend no deja el veredicto en `Pending` para siempre.
    #[test]
    fn fallo_del_backend_es_no_existe() {
        struct Roto;
        impl Backend for Roto {
            fn cwd(&self) -> Option<(String, String)> {
                None
            }
            fn stat(&self, _: &[String]) -> Result<Vec<Option<Kind>>, String> {
                Err("caído".into())
            }
        }
        let (tx, rx) = channel();
        let tx = Mutex::new(tx);
        let r = LinkResolver::new(Arc::new(Roto), "/p", move |s| {
            tx.lock().unwrap().send(s).unwrap()
        });
        let v = [Variant::new(Anchor::Root, "a")];
        r.check(&v);
        wait(&rx);
        assert_eq!(r.lookup(&v), Verdict::Unknown);
    }

    /// Helper antiguo (R56): `READ_FILE{max: 0}` en serie, ≤ 4 candidatos, se detiene en el primero que existe.
    #[test]
    fn respaldo_de_helper_antiguo() {
        let ps: Vec<String> = (0..6).map(|i| format!("/c/{i}")).collect();
        let mut vistos = vec![];
        let r = legacy_stat(&ps, |p| {
            vistos.push(p.to_string());
            Ok(match p {
                "/c/1" => Probe::Io,
                _ => Probe::NoEnt,
            })
        })
        .unwrap();
        assert_eq!(r, [None, Some(Kind::Dir)]);
        assert_eq!(vistos, ["/c/0", "/c/1"]);
        // archivo al tercero; nunca más de 4 sondeos
        let mut n = 0;
        let r = legacy_stat(&ps, |_| {
            n += 1;
            Ok(if n == 3 { Probe::Ok } else { Probe::NoEnt })
        })
        .unwrap();
        assert_eq!(r, [None, None, Some(Kind::File)]);
        let mut n = 0;
        let r = legacy_stat(&ps, |_| {
            n += 1;
            Ok(Probe::NoEnt)
        })
        .unwrap();
        assert_eq!((r.len(), n), (LEGACY_MAX, LEGACY_MAX));
        assert!(legacy_stat(&ps, |_| Err("caído".into())).is_err());
    }

    /// Un resolvedor con el respaldo: los candidatos más allá de los 4 sondeados cuentan como «no existe», sin quedar en Pending.
    #[test]
    fn candidatos_sin_sondear_no_dejan_pending() {
        struct Viejo(Mutex<Vec<String>>);
        impl Backend for Viejo {
            fn cwd(&self) -> Option<(String, String)> {
                None
            }
            fn stat(&self, p: &[String]) -> Result<Vec<Option<Kind>>, String> {
                legacy_stat(p, |x| {
                    self.0.lock().unwrap().push(x.into());
                    Ok(if x == "/m/0" { Probe::Ok } else { Probe::NoEnt })
                })
            }
        }
        let (tx, rx) = channel();
        let tx = Mutex::new(tx);
        let r = LinkResolver::new(Arc::new(Viejo(Mutex::new(vec![]))), "/p", move |s| {
            tx.lock().unwrap().send(s).unwrap()
        });
        let v: Vec<Variant> = (0..8)
            .map(|i| Variant::new(Anchor::Abs, format!("/m/{i}")))
            .collect();
        r.check(&v);
        wait(&rx);
        assert_eq!(r.lookup(&v), Verdict::Known(Kind::File, 0));
        assert_eq!(r.lookup(&v[1..]), Verdict::Unknown);
    }

    /// Sin helper: `fs::metadata` real sobre una carpeta temporal, y el tope con una E/S colgada.
    #[test]
    fn sin_helper_usa_fs_metadata_con_tope() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("f.txt"), "x").unwrap();
        std::fs::create_dir(d.path().join("sub")).unwrap();
        let base = d.path().to_path_buf();
        let b = LocalBackend::new(move |p| base.join(p.trim_start_matches('/')));
        let r = b
            .stat(&["/f.txt".into(), "/sub".into(), "/nada".into()])
            .unwrap();
        assert_eq!(r, [Some(Kind::File), Some(Kind::Dir), None]);
        assert_eq!(b.cwd(), None);
        let lento = LocalBackend::new(|_| {
            std::thread::sleep(Duration::from_millis(600));
            std::path::PathBuf::from("/")
        })
        .with_timeout(Duration::from_millis(100));
        let t0 = Instant::now();
        assert!(lento.stat(&["/x".into()]).is_err());
        assert!(t0.elapsed() < Duration::from_millis(400));
        // la conversión de Windows usa model::to_windows
        let w = LocalBackend::windows("Ubuntu");
        assert_eq!(
            (w.to_native)("/mnt/c/a/b"),
            std::path::PathBuf::from("C:\\a\\b")
        );
    }
}
