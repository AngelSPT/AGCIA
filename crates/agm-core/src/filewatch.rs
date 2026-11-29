//! Story 68 (FR-50; architecture §10.5d): recarga de archivos abiertos cambiados en disco por otro programa.
//! Sin UI y sin watches nuevos: [`FileWatchHub`] filtra las rutas que ya llegan al árbol (`tree::OnPaths`) por las de los
//! visores abiertos; el visor aplica un [`Debounce`], sondea UNA vez en un hilo de fondo ([`observe`]) y decide con la
//! lógica pura de [`decide`] (eco del propio guardado, búfer limpio/sucio, borrado). Todo lo de este módulo es comprobable
//! sin GPUI.
use crate::tree::{HelperPool, OnPaths, Root};
use sha2::{Digest, Sha256};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

/// Espera sin eventos antes de comprobar el disco (mismo orden que `agf::DEBOUNCE`).
pub const DEBOUNCE: Duration = Duration::from_millis(150);
/// Tope desde el primer evento de una ráfaga: una escritura continua también acaba reflejándose (AC1: < 1 s).
pub const MAX_WAIT: Duration = Duration::from_millis(500);
/// Pausa antes de confirmar una desaparición: una escritura atómica «temporal + rename» puede dejar un hueco breve.
const GONE_RECHECK: Duration = Duration::from_millis(60);

// ---------------------------------------------------------------------------------------------
// Sello del disco
// ---------------------------------------------------------------------------------------------

/// Lo último que el visor sabe del archivo en disco (lo que leyó o escribió). `mtime` y `size` son un atajo (un `stat`
/// sin leer); `sha256` (hex minúscula) es la verdad. `mtime == None` = aún sin conocer (tras guardar o abrir): la primera
/// comprobación lee y compara el hash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiskStamp {
    pub mtime: Option<SystemTime>,
    pub size: u64,
    pub sha256: String,
}

impl DiskStamp {
    /// Sello de contenido conocido sin `mtime` (recién abierto o guardado).
    pub fn of_sha(sha256: &str, size: u64) -> Self {
        DiskStamp {
            mtime: None,
            size,
            sha256: sha256.to_ascii_lowercase(),
        }
    }
}

pub fn sha_hex(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Qué vio una comprobación del disco.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Observed {
    /// El archivo no existe (borrado o renombrado).
    Gone,
    /// Existe. `data` = bytes leídos (hasta el tope), `None` si el `stat` coincidía con el sello y no hizo falta leer.
    Present {
        stamp: DiskStamp,
        data: Option<Vec<u8>>,
        truncated: bool,
    },
}

/// Comprueba el estado de `path`. `known` = último sello; `cap` = tope de lectura (el mismo con el que se leyó `known`,
/// para que el hash sea comparable). Bloqueante: hilo de fondo. WSL: lectura por el helper (no hay `stat` en el
/// protocolo; el sello va sin `mtime` y se decide por hash). Windows: `stat` y, solo si mtime/tamaño difieren, lectura.
pub fn observe(
    root: &Root,
    path: &str,
    pool: &HelperPool,
    known: Option<&DiskStamp>,
    cap: u64,
) -> Result<Observed, String> {
    match observe_once(root, path, pool, known, cap)? {
        Observed::Gone => {
            std::thread::sleep(GONE_RECHECK);
            observe_once(root, path, pool, known, cap)
        }
        o => Ok(o),
    }
}

fn observe_once(
    root: &Root,
    path: &str,
    pool: &HelperPool,
    known: Option<&DiskStamp>,
    cap: u64,
) -> Result<Observed, String> {
    match root {
        Root::Wsl { distro, .. } => match pool.read_file_code(distro, path, cap) {
            Ok((data, truncated, total)) => Ok(Observed::Present {
                stamp: DiskStamp {
                    mtime: None,
                    size: total,
                    sha256: sha_hex(&data),
                },
                data: Some(data),
                truncated,
            }),
            Err((Some(c), _)) if c == agm_proto::CODE_NOENT => Ok(Observed::Gone),
            Err((None, m)) if m.contains("No such file") || m.contains("os error 2") => {
                Ok(Observed::Gone)
            }
            Err((_, m)) => Err(m),
        },
        Root::Local { .. } => observe_local(std::path::Path::new(path), known, cap),
    }
}

/// Parte local de [`observe`] (también en Linux: pruebas).
pub fn observe_local(
    path: &std::path::Path,
    known: Option<&DiskStamp>,
    cap: u64,
) -> Result<Observed, String> {
    use std::io::Read;
    let f = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Observed::Gone),
        Err(e) => return Err(format!("no se pudo abrir {}: {e}", path.display())),
    };
    let meta = f.metadata().map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("no es un fichero regular".into());
    }
    let (mtime, size) = (meta.modified().ok(), meta.len());
    if let Some(k) = known {
        if mtime.is_some() && k.mtime == mtime && k.size == size {
            return Ok(Observed::Present {
                stamp: k.clone(),
                data: None,
                truncated: size > cap,
            });
        }
    }
    let mut buf = Vec::with_capacity(size.min(cap) as usize);
    f.take(cap)
        .read_to_end(&mut buf)
        .map_err(|e| e.to_string())?;
    Ok(Observed::Present {
        stamp: DiskStamp {
            mtime,
            size,
            sha256: sha_hex(&buf),
        },
        truncated: size > buf.len() as u64,
        data: Some(buf),
    })
}

// ---------------------------------------------------------------------------------------------
// Política (S117): estado externo y decisión
// ---------------------------------------------------------------------------------------------

/// Estado del archivo respecto del disco.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum ExtState {
    #[default]
    Clean,
    /// El disco cambió y el búfer tiene cambios sin guardar: banda «El archivo cambió en disco» (con la versión pendiente).
    Changed(DiskStamp),
    /// Borrado o renombrado desde fuera: el búfer se conserva y Guardar lo recrea.
    Deleted,
}

/// Qué observó la comprobación, reducido a lo que decide la política.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Obs<'a> {
    Gone,
    Present(&'a DiskStamp),
}

/// Qué hacer con el visor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Apply {
    Nothing,
    /// Búfer limpio y disco distinto: recarga silenciosa en el sitio.
    Reload,
    /// Búfer con cambios: banda «cambió en disco».
    Banner,
    /// Banda «borrado en disco».
    Gone,
}

/// Política única (hay que llamarla en el hilo de la UI, con `dirty` de ESE instante: R33). `known` = hash que el visor
/// cree que hay en disco (última lectura o guardado propio: así el eco del guardado no cuenta); `ignored` = hash de la
/// versión de disco que el usuario descartó con «Mantener los míos».
pub fn decide(
    dirty: bool,
    known: &str,
    ignored: Option<&str>,
    prev: &ExtState,
    obs: Obs,
) -> (ExtState, Apply) {
    match obs {
        Obs::Gone => (
            ExtState::Deleted,
            if *prev == ExtState::Deleted {
                Apply::Nothing
            } else {
                Apply::Gone
            },
        ),
        Obs::Present(s) if s.sha256.eq_ignore_ascii_case(known) => {
            (ExtState::Clean, Apply::Nothing)
        }
        Obs::Present(_) if !dirty => (ExtState::Clean, Apply::Reload),
        Obs::Present(s) if ignored.is_some_and(|i| i.eq_ignore_ascii_case(&s.sha256)) => {
            (ExtState::Clean, Apply::Nothing)
        }
        Obs::Present(s) => (ExtState::Changed(s.clone()), Apply::Banner),
    }
}

// ---------------------------------------------------------------------------------------------
// Debounce
// ---------------------------------------------------------------------------------------------

/// Agrupa ráfagas de eventos: dispara cuando pasa `wait` sin eventos nuevos, o `max` desde el primero.
#[derive(Debug, Clone)]
pub struct Debounce {
    first: Option<Instant>,
    last: Option<Instant>,
    wait: Duration,
    max: Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Due {
    /// Nada pendiente.
    Idle,
    /// Aún no: volver a mirar dentro de este tiempo.
    Wait(Duration),
    /// Comprobar ya (se reinicia).
    Fire,
}

impl Default for Debounce {
    fn default() -> Self {
        Self::new(DEBOUNCE, MAX_WAIT)
    }
}

impl Debounce {
    pub fn new(wait: Duration, max: Duration) -> Self {
        Debounce {
            first: None,
            last: None,
            wait,
            max,
        }
    }
    /// Anota un evento. `true` = es el primero de la ráfaga (quien llama arma el temporizador).
    pub fn hit(&mut self, now: Instant) -> bool {
        let first = self.first.is_none();
        self.first.get_or_insert(now);
        self.last = Some(now);
        first
    }
    pub fn pending(&self) -> bool {
        self.first.is_some()
    }
    pub fn due(&mut self, now: Instant) -> Due {
        let (Some(first), Some(last)) = (self.first, self.last) else {
            return Due::Idle;
        };
        let at = (last + self.wait).min(first + self.max);
        if now >= at {
            self.first = None;
            self.last = None;
            Due::Fire
        } else {
            Due::Wait(at - now)
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Posición conservada
// ---------------------------------------------------------------------------------------------

/// `(línea, columna)` de antes aplicada a un texto nuevo de `n_lines` líneas (`len_of(l)` = caracteres de la línea `l`):
/// la línea se acota a la última y la columna a la longitud de la línea. El tercer valor es `true` si no hubo que acotar.
pub fn keep_line_col(
    line: usize,
    col: usize,
    n_lines: usize,
    len_of: impl Fn(usize) -> usize,
) -> (usize, usize, bool) {
    let last = n_lines.saturating_sub(1);
    let l = line.min(last);
    let c = col.min(len_of(l));
    (l, c, l == line && c == col)
}

/// Posición ANTES de una recarga automática: (línea, columna, línea superior) originales y (cursor en caracteres, línea
/// superior) que quedaron tras aplicarla.
pub type PosMemo = (usize, usize, usize, usize, usize);

/// Un escritor no atómico trunca y reescribe: una lectura a mitad deja el archivo corto y acota la posición. Si desde la
/// recarga anterior el usuario no movió ni el cursor ni el scroll (`cur_char`/`top_now` siguen siendo los resultantes), se
/// parte de la posición ORIGINAL guardada en `memo`; si no, de la actual `(line, col, top_now)`.
pub fn origin(
    memo: Option<PosMemo>,
    cur_char: usize,
    top_now: usize,
    line: usize,
    col: usize,
) -> (usize, usize, usize) {
    match memo {
        Some((l, c, t, at, top_after)) if at == cur_char && top_after == top_now => (l, c, t),
        _ => (line, col, top_now),
    }
}

// ---------------------------------------------------------------------------------------------
// Hub de rutas abiertas
// ---------------------------------------------------------------------------------------------

/// Ruta comparable: separadores `/`, sin prefijo `\\?\`, sin `/` final y, en Windows, sin distinguir mayúsculas.
pub fn norm_path(p: &str, ci: bool) -> String {
    let mut s = p.replace('\\', "/");
    if let Some(r) = s.strip_prefix("//?/") {
        s = r.to_string();
    }
    while s.len() > 1 && s.ends_with('/') {
        s.pop();
    }
    if ci {
        s = s.to_lowercase();
    }
    s
}

/// ¿Un evento sobre `ev` afecta al archivo `open`? (el propio archivo o una carpeta que lo contiene: rename/borrado de carpeta).
pub fn touches(open: &str, ev: &str) -> bool {
    open == ev
        || (open.len() > ev.len() && open.starts_with(ev) && open.as_bytes()[ev.len()] == b'/')
}

struct HubInner {
    ci: bool,
    /// `(dueño, ruta normalizada, ruta tal cual)` de los visores abiertos de la pestaña.
    open: Mutex<Vec<(u64, String, String)>>,
    pending: Mutex<Vec<String>>,
    wake: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
}

/// Conjunto de rutas abiertas en visores de una pestaña y receptor de `on_paths`. Sin visores abiertos no hace nada.
/// Acumula (para [`take`](Self::take), tras despertar a la UI) solo las rutas abiertas que el evento toca.
#[derive(Clone)]
pub struct FileWatchHub {
    inner: Arc<HubInner>,
}

impl FileWatchHub {
    /// `ci` = comparar sin distinguir mayúsculas (rutas de Windows).
    pub fn new(ci: bool) -> Self {
        FileWatchHub {
            inner: Arc::new(HubInner {
                ci,
                open: Mutex::new(Vec::new()),
                pending: Mutex::new(Vec::new()),
                wake: Mutex::new(None),
            }),
        }
    }

    /// Para qué raíz: Windows no distingue mayúsculas.
    pub fn for_root(root: &Root) -> Self {
        Self::new(matches!(root, Root::Local { .. }) && cfg!(windows))
    }

    /// Cierre que despierta a la UI cuando hay rutas pendientes (un envío por canal: barato).
    pub fn set_wake(&self, f: Arc<dyn Fn() + Send + Sync>) {
        *self.inner.wake.lock().unwrap() = Some(f);
    }

    /// El dueño `owner` (un visor) pasa a mostrar `path` (`None` = ya no muestra nada).
    pub fn set(&self, owner: u64, path: Option<&str>) {
        let mut o = self.inner.open.lock().unwrap();
        o.retain(|(id, _, _)| *id != owner);
        if let Some(p) = path {
            o.push((owner, norm_path(p, self.inner.ci), p.to_string()));
        }
    }

    pub fn is_empty(&self) -> bool {
        self.inner.open.lock().unwrap().is_empty()
    }

    /// Receptor para `tree::spawn_tree_full(.., on_paths)` (se compone con el de `agf` con [`both`]).
    pub fn on_paths(&self) -> OnPaths {
        let me = self.clone();
        Arc::new(move |paths: &[String]| me.feed(paths))
    }

    fn feed(&self, paths: &[String]) {
        let hits: Vec<String> = {
            let open = self.inner.open.lock().unwrap();
            if open.is_empty() {
                return;
            }
            let evs: Vec<String> = paths.iter().map(|p| norm_path(p, self.inner.ci)).collect();
            open.iter()
                .filter(|(_, n, _)| evs.iter().any(|e| touches(n, e)))
                .map(|(_, _, orig)| orig.clone())
                .collect()
        };
        if hits.is_empty() {
            return;
        }
        {
            let mut p = self.inner.pending.lock().unwrap();
            for h in hits {
                if !p.contains(&h) {
                    p.push(h);
                }
            }
        }
        let wake = self.inner.wake.lock().unwrap().clone();
        if let Some(w) = wake {
            w();
        }
    }

    /// Rutas abiertas tocadas desde la última vez (sin duplicados).
    pub fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.inner.pending.lock().unwrap())
    }
}

/// Compone dos receptores de rutas (el de `agf` y el del hub): ambos reciben cada evento.
pub fn both(a: OnPaths, b: OnPaths) -> OnPaths {
    Arc::new(move |p: &[String]| {
        a(p);
        b(p);
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn st(sha: &str) -> DiskStamp {
        DiskStamp::of_sha(sha, 1)
    }

    #[test]
    fn el_eco_del_guardado_no_hace_nada_con_o_sin_cambios() {
        // tras guardar, `known` = hash guardado: el evento del propio guardado trae el mismo hash
        for dirty in [false, true] {
            let s = st("aa");
            assert_eq!(
                decide(dirty, "aa", None, &ExtState::Clean, Obs::Present(&s)),
                (ExtState::Clean, Apply::Nothing)
            );
        }
    }

    #[test]
    fn limpio_recarga_y_sucio_avisa() {
        let s = st("bb");
        assert_eq!(
            decide(false, "aa", None, &ExtState::Clean, Obs::Present(&s)),
            (ExtState::Clean, Apply::Reload)
        );
        assert_eq!(
            decide(true, "aa", None, &ExtState::Clean, Obs::Present(&s)),
            (ExtState::Changed(s.clone()), Apply::Banner)
        );
    }

    #[test]
    fn mantener_ignora_ese_cambio_pero_no_uno_posterior() {
        let (b, c) = (st("bb"), st("cc"));
        assert_eq!(
            decide(true, "aa", Some("bb"), &ExtState::Clean, Obs::Present(&b)),
            (ExtState::Clean, Apply::Nothing)
        );
        assert_eq!(
            decide(true, "aa", Some("bb"), &ExtState::Clean, Obs::Present(&c)),
            (ExtState::Changed(c.clone()), Apply::Banner)
        );
        // con la banda ya visible y otro cambio: solo se actualiza el pendiente (un único Banner, sin apilar)
        assert_eq!(
            decide(true, "aa", None, &ExtState::Changed(b), Obs::Present(&c)),
            (ExtState::Changed(c), Apply::Banner)
        );
    }

    #[test]
    fn si_el_disco_vuelve_a_lo_conocido_la_banda_se_quita() {
        let a = st("aa");
        assert_eq!(
            decide(
                true,
                "aa",
                None,
                &ExtState::Changed(st("bb")),
                Obs::Present(&a)
            ),
            (ExtState::Clean, Apply::Nothing)
        );
        assert_eq!(
            decide(true, "aa", None, &ExtState::Deleted, Obs::Present(&a)),
            (ExtState::Clean, Apply::Nothing)
        );
    }

    #[test]
    fn borrado_conserva_y_se_avisa_una_vez() {
        assert_eq!(
            decide(false, "aa", None, &ExtState::Clean, Obs::Gone),
            (ExtState::Deleted, Apply::Gone)
        );
        assert_eq!(
            decide(true, "aa", None, &ExtState::Clean, Obs::Gone),
            (ExtState::Deleted, Apply::Gone)
        );
        assert_eq!(
            decide(true, "aa", None, &ExtState::Deleted, Obs::Gone),
            (ExtState::Deleted, Apply::Nothing)
        );
        // reaparece distinto: limpio recarga, sucio avisa
        let s = st("bb");
        assert_eq!(
            decide(false, "aa", None, &ExtState::Deleted, Obs::Present(&s)).1,
            Apply::Reload
        );
        assert_eq!(
            decide(true, "aa", None, &ExtState::Deleted, Obs::Present(&s)).1,
            Apply::Banner
        );
    }

    #[test]
    fn debounce_agrupa_una_rafaga_de_100_en_una_sola_comprobacion() {
        let t0 = Instant::now();
        let mut d = Debounce::new(Duration::from_millis(150), Duration::from_millis(500));
        let mut timers = 0;
        for i in 0..100u64 {
            if d.hit(t0 + Duration::from_millis(i)) {
                timers += 1;
            }
        }
        assert_eq!(timers, 1, "un solo temporizador por ráfaga");
        // aún dentro de la ventana: espera lo que falte (último evento a 99 ms + 150 ms)
        assert_eq!(
            d.due(t0 + Duration::from_millis(120)),
            Due::Wait(Duration::from_millis(99 + 150 - 120))
        );
        assert_eq!(d.due(t0 + Duration::from_millis(250)), Due::Fire);
        assert_eq!(
            d.due(t0 + Duration::from_millis(900)),
            Due::Idle,
            "tras disparar no queda nada pendiente"
        );
        assert!(!d.pending());
    }

    #[test]
    fn debounce_con_escritura_continua_dispara_por_el_tope() {
        let t0 = Instant::now();
        let mut d = Debounce::new(Duration::from_millis(150), Duration::from_millis(500));
        for i in 0..40u64 {
            d.hit(t0 + Duration::from_millis(i * 20)); // un evento cada 20 ms durante 800 ms
        }
        assert_eq!(d.due(t0 + Duration::from_millis(500)), Due::Fire);
    }

    #[test]
    fn la_posicion_se_conserva_acotada() {
        let len = |l: usize| [10, 3, 0][l];
        assert_eq!(keep_line_col(1, 2, 3, len), (1, 2, true));
        assert_eq!(
            keep_line_col(1, 9, 3, len),
            (1, 3, false),
            "columna acotada a la línea"
        );
        assert_eq!(
            keep_line_col(50, 0, 3, len),
            (2, 0, false),
            "el archivo se acortó: la última línea"
        );
        assert_eq!(keep_line_col(0, 0, 0, |_| 0), (0, 0, true));
    }

    #[test]
    fn una_lectura_a_mitad_de_escritura_no_pierde_la_posicion_original() {
        // 1ª recarga: el archivo se leyó truncado (1 línea): posición original (31, 4, top 20) acotada a (0, 0, top 0)
        let (l, c, t) = origin(None, 500, 20, 31, 4);
        assert_eq!((l, c, t), (31, 4, 20));
        let memo: PosMemo = (l, c, t, 0, 0);
        // 2ª recarga (archivo completo): cursor y scroll siguen donde los dejó la 1ª ⇒ se vuelve a la original
        assert_eq!(origin(Some(memo), 0, 0, 0, 0), (31, 4, 20));
        // si el usuario movió el cursor o el scroll entre las dos, manda lo actual
        assert_eq!(origin(Some(memo), 7, 0, 1, 2), (1, 2, 0));
        assert_eq!(origin(Some(memo), 0, 5, 0, 0), (0, 0, 5));
    }

    #[test]
    fn normaliza_rutas_de_windows_y_linux() {
        assert_eq!(norm_path("C:\\Proy\\src\\a.rs", true), "c:/proy/src/a.rs");
        assert_eq!(norm_path("\\\\?\\C:\\Proy\\a.rs", true), "c:/proy/a.rs");
        assert_eq!(norm_path("/home/u/p/", false), "/home/u/p");
        assert_eq!(norm_path("/home/U/p", false), "/home/U/p");
        assert!(touches("/p/a.rs", "/p/a.rs"));
        assert!(touches("/p/d/a.rs", "/p/d"), "una carpeta que lo contiene");
        assert!(!touches("/p/dd/a.rs", "/p/d"), "prefijo que no es carpeta");
        assert!(!touches("/p/a.rs", "/p/b.rs"));
    }

    #[test]
    fn el_hub_solo_despierta_por_rutas_abiertas() {
        let hub = FileWatchHub::new(false);
        let n = Arc::new(AtomicUsize::new(0));
        let n2 = n.clone();
        hub.set_wake(Arc::new(move || {
            n2.fetch_add(1, Ordering::SeqCst);
        }));
        let f = hub.on_paths();
        f(&["/p/a.rs".to_string()]);
        assert_eq!(
            n.load(Ordering::SeqCst),
            0,
            "sin visores abiertos no hace nada"
        );
        hub.set(1, Some("/p/src/a.rs"));
        f(&["/p/otro.rs".to_string(), "/p/src/b.rs".to_string()]);
        assert_eq!(n.load(Ordering::SeqCst), 0);
        f(&["/p/src/a.rs".to_string()]);
        f(&["/p/src".to_string()]);
        assert_eq!(n.load(Ordering::SeqCst), 2);
        assert_eq!(
            hub.take(),
            vec!["/p/src/a.rs".to_string()],
            "sin duplicados"
        );
        assert!(hub.take().is_empty());
        hub.set(1, None);
        assert!(hub.is_empty());
        f(&["/p/src/a.rs".to_string()]);
        assert_eq!(n.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn observa_local_escritura_atomica_borrado_y_eco() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.txt");
        assert_eq!(observe_local(&p, None, 1 << 20).unwrap(), Observed::Gone);
        std::fs::write(&p, "uno").unwrap();
        let Observed::Present { stamp, data, .. } = observe_local(&p, None, 1 << 20).unwrap()
        else {
            panic!()
        };
        assert_eq!(data.as_deref(), Some(&b"uno"[..]));
        assert_eq!(stamp.sha256, sha_hex(b"uno"));
        // mismo mtime y tamaño: atajo sin leer
        let Observed::Present { data, .. } = observe_local(&p, Some(&stamp), 1 << 20).unwrap()
        else {
            panic!()
        };
        assert!(data.is_none());
        // «temporal + rename» (escritura atómica de otros programas) = modificación, nunca borrado
        let tmp = dir.path().join(".a.txt.tmp");
        std::fs::write(&tmp, "dos!").unwrap();
        std::fs::rename(&tmp, &p).unwrap();
        let Observed::Present { stamp: s2, .. } = observe_local(&p, Some(&stamp), 1 << 20).unwrap()
        else {
            panic!()
        };
        assert_eq!(s2.sha256, sha_hex(b"dos!"));
        assert_eq!(
            decide(
                false,
                &stamp.sha256,
                None,
                &ExtState::Clean,
                Obs::Present(&s2)
            )
            .1,
            Apply::Reload
        );
        std::fs::remove_file(&p).unwrap();
        assert_eq!(
            observe_local(&p, Some(&s2), 1 << 20).unwrap(),
            Observed::Gone
        );
    }

    #[test]
    fn el_tope_de_lectura_marca_truncado() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("big.txt");
        std::fs::write(&p, vec![b'x'; 100]).unwrap();
        let Observed::Present {
            truncated, data, ..
        } = observe_local(&p, None, 10).unwrap()
        else {
            panic!()
        };
        assert!(truncated);
        assert_eq!(data.unwrap().len(), 10);
    }
}
