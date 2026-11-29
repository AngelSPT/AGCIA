//! Carpetas favoritas y recientes (story 43, architecture §9.3, FR-29/30, S57/S64). Núcleo sin UI.
//!
//! `<state_dir>/folders.json` = `{version:1, favorites:[{path}], recents:[{path, at_ms}]}`. La clave de identidad es
//! [`key`] (`to_wsl` con minúsculas ASCII solo bajo `/mnt/<unidad>/`): `C:\x`, `c:\X` y `\\wsl$\…` de la misma
//! carpeta no se duplican. `FolderBook` es puro (sin disco ni reloj); `FolderStore` lo persiste con el
//! `write_atomic` de `state.rs` desde un hilo de fondo que solo existe tras el primer guardado y bloquea en `recv`
//! (sin temporizadores).
use crate::diag::LockOk;
use crate::model::to_wsl;
use crate::state::{free_bad_path_for, write_atomic};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Versión del esquema de `folders.json`.
pub const FOLDERS_VERSION: u32 = 1;
/// Tope de recientes (S57); los favoritos no cuentan.
pub const MAX_RECENTS: usize = 10;
/// Tope defensivo de favoritas al leer un fichero a mano.
const MAX_FAVORITES: usize = 500;
pub const FILE: &str = "folders.json";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Favorite {
    pub path: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recent {
    pub path: String,
    pub at_ms: u64,
}

/// Clave de identidad de una carpeta: `to_wsl("", origin)`, con minúsculas ASCII solo bajo `/mnt/<unidad>/` (Windows no
/// distingue mayúsculas; en Linux sí). `None` = ruta no válida (o con caracteres de control).
pub fn key(origin: &str) -> Option<String> {
    if crate::wsl::has_control(origin) {
        return None;
    }
    let w = to_wsl("", origin)?;
    Some(if drive_of(&w).is_some() {
        w.to_ascii_lowercase()
    } else {
        w
    })
}

/// Letra de unidad si `k` cuelga de `/mnt/<unidad>`.
fn drive_of(k: &str) -> Option<char> {
    let r = k.strip_prefix("/mnt/")?;
    let (d, _) = r.split_once('/').unwrap_or((r, ""));
    let mut c = d.chars();
    let l = c.next()?;
    (c.next().is_none() && l.is_ascii_alphabetic()).then_some(l.to_ascii_lowercase())
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FolderBook {
    pub favorites: Vec<Favorite>,
    /// MRU: la más reciente primero.
    pub recents: Vec<Recent>,
}

#[derive(Serialize)]
struct OutFile<'a> {
    version: u32,
    favorites: &'a [Favorite],
    recents: &'a [Recent],
}

/// Resultado de interpretar un `folders.json`.
#[derive(Debug, PartialEq, Eq)]
pub enum Parsed {
    Ok(FolderBook),
    /// `version` mayor que la conocida: se ignora y NO se sobrescribe.
    Newer,
    /// Ilegible.
    Bad,
}

impl FolderBook {
    /// Interpreta el contenido. Tolerante: entradas con ruta inválida, sin texto o duplicadas se descartan.
    pub fn parse(bytes: &[u8]) -> Parsed {
        let Ok(v) = serde_json::from_slice::<serde_json::Value>(bytes) else {
            return Parsed::Bad;
        };
        let Some(obj) = v.as_object() else {
            return Parsed::Bad;
        };
        match obj.get("version").and_then(|x| x.as_u64()) {
            Some(n) if n > FOLDERS_VERSION as u64 => return Parsed::Newer,
            Some(_) => {}
            None => return Parsed::Bad,
        }
        let list = |name: &str| {
            obj.get(name)
                .and_then(|x| x.as_array())
                .cloned()
                .unwrap_or_default()
        };
        let mut seen = HashSet::new();
        let favorites = list("favorites")
            .iter()
            .filter_map(|e| {
                e.get("path")?
                    .as_str()
                    .map(str::trim)
                    .filter(|p| !p.is_empty())
                    .map(String::from)
            })
            .filter(|p| key(p).is_some_and(|k| seen.insert(k)))
            .take(MAX_FAVORITES)
            .map(|path| Favorite { path })
            .collect();
        let mut seen = HashSet::new();
        let mut recents: Vec<Recent> = list("recents")
            .iter()
            .filter_map(|e| {
                let p = e.get("path")?.as_str()?.trim();
                let at = e.get("at_ms").and_then(|a| a.as_u64()).unwrap_or(0);
                (!p.is_empty()).then(|| Recent {
                    path: p.to_string(),
                    at_ms: at,
                })
            })
            .collect();
        recents.sort_by_key(|r| std::cmp::Reverse(r.at_ms)); // estable: a igual instante manda el orden del fichero
        recents.retain(|r| key(&r.path).is_some_and(|k| seen.insert(k)));
        recents.truncate(MAX_RECENTS);
        Parsed::Ok(FolderBook { favorites, recents })
    }

    pub fn to_json(&self) -> Vec<u8> {
        serde_json::to_vec_pretty(&OutFile {
            version: FOLDERS_VERSION,
            favorites: &self.favorites,
            recents: &self.recents,
        })
        .unwrap_or_default()
    }

    /// Abrir/activar `path` explícitamente: sube a la cabeza de recientes (sin duplicados, tope 10). Devuelve `false`
    /// si la ruta no es válida (no cambia nada).
    pub fn touch(&mut self, path: &str, now_ms: u64) -> bool {
        let Some(k) = key(path) else { return false };
        self.recents.retain(|r| key(&r.path).as_deref() != Some(&k));
        self.recents.insert(
            0,
            Recent {
                path: path.trim().to_string(),
                at_ms: now_ms,
            },
        );
        self.recents.truncate(MAX_RECENTS);
        true
    }

    /// Fija como favorita (idempotente). `false` = ruta inválida o ya estaba.
    pub fn pin(&mut self, path: &str) -> bool {
        if key(path).is_none() || self.is_favorite(path) {
            return false;
        }
        self.favorites.push(Favorite {
            path: path.trim().to_string(),
        });
        true
    }

    pub fn unpin(&mut self, path: &str) -> bool {
        let Some(k) = key(path) else { return false };
        let n = self.favorites.len();
        self.favorites
            .retain(|f| key(&f.path).as_deref() != Some(&k));
        self.favorites.len() != n
    }

    pub fn is_favorite(&self, path: &str) -> bool {
        key(path).is_some_and(|k| {
            self.favorites
                .iter()
                .any(|f| key(&f.path).as_deref() == Some(&k))
        })
    }

    pub fn remove_recent(&mut self, path: &str) -> bool {
        let Some(k) = key(path) else { return false };
        let n = self.recents.len();
        self.recents.retain(|r| key(&r.path).as_deref() != Some(&k));
        self.recents.len() != n
    }

    pub fn clear_recents(&mut self) -> bool {
        let had = !self.recents.is_empty();
        self.recents.clear();
        had
    }
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

enum Msg {
    Save(Vec<u8>),
    Flush(Sender<()>),
}

/// `FolderBook` persistido; se comparte por `Arc` y es seguro entre hilos.
pub struct FolderStore {
    dir: PathBuf,
    book: Mutex<FolderBook>,
    /// `folders.json` de versión mayor: se trabaja en memoria pero NUNCA se escribe.
    read_only: bool,
    tx: OnceLock<Sender<Msg>>,
}

impl FolderStore {
    /// Carga `<dir>/folders.json` (nunca falla). Ilegible ⇒ vacío y el original queda como `.bad`; de versión mayor ⇒
    /// vacío, solo lectura y el fichero intacto.
    pub fn open(dir: &Path) -> FolderStore {
        let p = dir.join(FILE);
        let (book, read_only) = match std::fs::read(&p) {
            Err(_) => (FolderBook::default(), false),
            Ok(b) => match FolderBook::parse(&b) {
                Parsed::Ok(book) => (book, false),
                Parsed::Newer => (FolderBook::default(), true),
                Parsed::Bad => {
                    let _ = std::fs::rename(&p, free_bad_path_for(dir, FILE));
                    (FolderBook::default(), false)
                }
            },
        };
        FolderStore {
            dir: dir.to_path_buf(),
            book: Mutex::new(book),
            read_only,
            tx: OnceLock::new(),
        }
    }

    pub fn read_only(&self) -> bool {
        self.read_only
    }

    pub fn snapshot(&self) -> FolderBook {
        self.book.lock_ok().clone()
    }

    fn mutate(&self, f: impl FnOnce(&mut FolderBook) -> bool) -> bool {
        let (changed, bytes) = {
            let mut b = self.book.lock_ok();
            let c = f(&mut b);
            (c, c.then(|| b.to_json()))
        };
        if let (Some(bytes), false) = (bytes, self.read_only) {
            self.save(bytes);
        }
        changed
    }

    /// Entrega los bytes al hilo escritor (creado en el primer guardado). Nunca bloquea al llamante.
    fn save(&self, bytes: Vec<u8>) {
        let tx = self.tx.get_or_init(|| {
            let (tx, rx) = channel::<Msg>();
            let dir = self.dir.clone();
            let _ = std::thread::Builder::new()
                .name("agm-folders".into())
                .spawn(move || {
                    while let Ok(first) = rx.recv() {
                        let mut latest = None;
                        let mut acks: Vec<Sender<()>> = vec![];
                        let mut handle = |m: Msg| match m {
                            Msg::Save(b) => latest = Some(b),
                            Msg::Flush(a) => acks.push(a),
                        };
                        handle(first);
                        while let Ok(m) = rx.try_recv() {
                            handle(m);
                        }
                        if let Some(b) = latest {
                            let _ = write_atomic(&dir, FILE, &b); // si falla, la lista sigue en memoria
                        }
                        for a in acks {
                            let _ = a.send(());
                        }
                    }
                });
            tx
        });
        let _ = tx.send(Msg::Save(bytes));
    }

    /// Espera a que se haya escrito todo lo pendiente (pruebas y cierre ordenado).
    pub fn flush(&self) {
        if let Some(tx) = self.tx.get() {
            let (a, r) = channel();
            if tx.send(Msg::Flush(a)).is_ok() {
                let _ = r.recv_timeout(Duration::from_secs(5));
            }
        }
    }

    pub fn touch(&self, path: &str) -> bool {
        self.mutate(|b| b.touch(path, now_ms()))
    }
    pub fn pin(&self, path: &str) -> bool {
        self.mutate(|b| b.pin(path))
    }
    pub fn unpin(&self, path: &str) -> bool {
        self.mutate(|b| b.unpin(path))
    }
    pub fn remove_recent(&self, path: &str) -> bool {
        self.mutate(|b| b.remove_recent(path))
    }
    pub fn clear_recents(&self) -> bool {
        self.mutate(|b| b.clear_recents())
    }
}

// --- Existencia (AC3) -----------------------------------------------------------------------------------------

/// Guion del lote: UNA línea `1`/`0` por argumento, en orden. Las rutas viajan como argv separados (nunca dentro del
/// texto del guion), así que espacios, comillas, `$()` o ñ no se interpretan.
pub const BATCH_SCRIPT: &str = r#"for p; do if [ -d "$p" ]; then echo 1; else echo 0; fi; done"#;

/// argv del lote (tras `wsl.exe -d <distro> --exec`): `sh -c <guion> sh <ruta>…`.
pub fn batch_argv(keys: &[String]) -> Vec<String> {
    ["sh", "-c", BATCH_SCRIPT, "sh"]
        .iter()
        .map(|s| s.to_string())
        .chain(keys.iter().cloned())
        .collect()
}

/// Interpreta la salida del lote; `None` si no hay una línea `0`/`1` válida por ruta.
pub fn parse_batch(out: &str, n: usize) -> Option<Vec<bool>> {
    let lines: Vec<&str> = out
        .lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .collect();
    (lines.len() == n && lines.iter().all(|l| matches!(*l, "0" | "1")))
        .then(|| lines.iter().map(|l| *l == "1").collect())
}

/// UN `wsl.exe --exec sh -c …` para todas las rutas Linux. `None` = no se pudo comprobar.
pub fn wsl_batch(distro: &str, keys: &[String]) -> Option<Vec<bool>> {
    let argv = batch_argv(keys);
    let refs: Vec<&str> = argv.iter().map(String::as_str).collect();
    let o = crate::wsl::exec_command(distro, &refs).output().ok()?;
    o.status
        .success()
        .then(|| parse_batch(&String::from_utf8_lossy(&o.stdout), keys.len()))
        .flatten()
}

/// Caché de existencia (30 s por entrada).
pub struct ExistCache {
    ttl: Duration,
    map: HashMap<String, (bool, Instant)>,
}

impl Default for ExistCache {
    fn default() -> Self {
        ExistCache {
            ttl: Duration::from_secs(30),
            map: HashMap::new(),
        }
    }
}

impl ExistCache {
    /// ¿Existe cada carpeta (rutas originales)? Orden de salida = orden de entrada. Rutas inválidas ⇒ `false`.
    /// Con `win_dirs`, las de unidad (`/mnt/<d>/…`) se comprueban con `win_check` (en Windows, `fs::metadata`) y el
    /// resto en UN solo `batch`. Si el lote falla, esas rutas se dan por existentes y no se cachean (no se atenúa nada).
    pub fn check(
        &mut self,
        paths: &[String],
        now: Instant,
        win_dirs: bool,
        win_check: impl Fn(&str) -> bool,
        batch: impl FnOnce(&[String]) -> Option<Vec<bool>>,
    ) -> Vec<bool> {
        let keys: Vec<Option<String>> = paths.iter().map(|p| key(p)).collect();
        let mut res: Vec<Option<bool>> = vec![None; paths.len()];
        let mut pending: Vec<usize> = vec![];
        for (i, k) in keys.iter().enumerate() {
            let Some(k) = k else {
                res[i] = Some(false);
                continue;
            };
            if let Some((v, at)) = self.map.get(k) {
                if now.saturating_duration_since(*at) < self.ttl {
                    res[i] = Some(*v);
                    continue;
                }
            }
            if win_dirs && drive_of(k).is_some() {
                let v = win_check(k);
                self.map.insert(k.clone(), (v, now));
                res[i] = Some(v);
            } else {
                pending.push(i);
            }
        }
        if !pending.is_empty() {
            let mut uniq: Vec<String> = vec![];
            for &i in &pending {
                let k = keys[i].clone().unwrap();
                if !uniq.contains(&k) {
                    uniq.push(k);
                }
            }
            match batch(&uniq) {
                Some(v) => {
                    for (k, e) in uniq.iter().zip(&v) {
                        self.map.insert(k.clone(), (*e, now));
                    }
                    for &i in &pending {
                        let pos = uniq
                            .iter()
                            .position(|u| Some(u) == keys[i].as_ref())
                            .unwrap();
                        res[i] = Some(v[pos]);
                    }
                }
                None => {
                    for &i in &pending {
                        res[i] = Some(true);
                    }
                }
            }
        }
        res.into_iter().map(|r| r.unwrap_or(true)).collect()
    }

    /// Comprobación real: Windows con `fs::metadata`, el resto en un lote de `wsl.exe`.
    pub fn check_real(&mut self, distro: &str, paths: &[String]) -> Vec<bool> {
        self.check(
            paths,
            Instant::now(),
            cfg!(windows),
            |k| {
                let w = crate::model::to_windows(k, distro);
                std::fs::metadata(w).map(|m| m.is_dir()).unwrap_or(false)
            },
            |keys| wsl_batch(distro, keys),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn tmp(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("agm-folders-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn clave_rechaza_unc_que_no_es_wsl_y_resuelve_puntos_puntos() {
        // QA 43 D1
        assert_eq!(key(r"\\servidor\recurso\x"), None);
        assert_eq!(key(r"\\?\UNC\servidor\recurso\x"), None);
        assert_eq!(key(r"C:\x\..\y"), key(r"c:\y"));
        assert_eq!(key("/home/u/a/../b/./c").as_deref(), Some("/home/u/b/c"));
        assert_eq!(key("/../../x").as_deref(), Some("/x"));
        let mut b = FolderBook::default();
        assert!(
            !b.touch(r"\\servidor\recurso\x", 1),
            "el UNC no entra en recientes"
        );
        assert!(b.recents.is_empty());
    }

    #[test]
    fn el_flush_deja_lo_ultimo_en_disco() {
        // QA 43 D2: tras `flush()` el fichero ya contiene el último toque (cierre ordenado de la app).
        let d = tmp("flush");
        let s = FolderStore::open(&d);
        for i in 0..50 {
            s.touch(&format!("/home/u/p{i}"));
        }
        s.flush();
        let on_disk = FolderStore::open(&d).snapshot();
        assert_eq!(
            on_disk.recents.first().map(|r| r.path.as_str()),
            Some("/home/u/p49")
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn clave_normaliza_unidad_y_unc_sin_tocar_linux() {
        let a = key(r"C:\Users\Angel\Proy").unwrap();
        assert_eq!(a, "/mnt/c/users/angel/proy");
        assert_eq!(key(r"c:\users\ANGEL\proy"), Some(a.clone()));
        assert_eq!(key("/mnt/c/Users/angel/PROY/"), Some(a));
        assert_eq!(key(r"\\wsl$\Ubuntu\home\Angel\X").unwrap(), "/home/Angel/X");
        assert_eq!(
            key(r"\\wsl.localhost\Ubuntu\home\Angel\X"),
            key("/home/Angel/X")
        );
        assert_ne!(key("/home/a/Proj"), key("/home/a/proj"));
        assert_eq!(key("/mnt/wsl/Foo").unwrap(), "/mnt/wsl/Foo"); // no es una unidad
        assert_eq!(key("relativa"), None);
        assert_eq!(key("/tmp/a\nb"), None);
    }

    #[test]
    fn abrir_a_b_a_deja_a_b_y_sin_duplicar_por_grafia() {
        let mut b = FolderBook::default();
        b.touch("/home/a", 1);
        b.touch("/home/b", 2);
        b.touch("/home/a", 3);
        let ps: Vec<&str> = b.recents.iter().map(|r| r.path.as_str()).collect();
        assert_eq!(ps, ["/home/a", "/home/b"]);
        b.touch(r"C:\x", 4);
        b.touch(r"c:\X", 5);
        b.touch(r"\\wsl$\Ubuntu\mnt\c\x", 6); // misma carpeta que C:\x
        assert_eq!(b.recents.len(), 3);
        assert_eq!(b.recents[0].path, r"\\wsl$\Ubuntu\mnt\c\x");
        assert!(!b.touch("relativa", 7));
    }

    #[test]
    fn tope_de_10_recientes_y_favoritas_fuera_del_tope() {
        let mut b = FolderBook::default();
        b.pin("/home/fav");
        for i in 0..15 {
            b.touch(&format!("/home/p{i}"), i);
        }
        b.touch("/home/fav", 99);
        assert_eq!(b.recents.len(), MAX_RECENTS);
        assert_eq!(b.recents[0].path, "/home/fav"); // una favorita sigue en recientes
        assert_eq!(b.recents[9].path, "/home/p6");
        assert!(b.is_favorite("/home/fav"));
        assert!(!b.pin("/home/fav"), "idempotente");
        assert_eq!(b.favorites.len(), 1);
        assert!(!b.is_favorite("/HOME/fav"), "Linux distingue mayúsculas");
        assert!(b.unpin("/home/fav") && !b.unpin("/home/fav"));
        assert!(b.remove_recent("/home/fav") && !b.remove_recent("/home/fav"));
        assert!(b.clear_recents() && !b.clear_recents());
    }

    #[test]
    fn favoritas_sin_distinguir_mayusculas_en_unidades() {
        let mut b = FolderBook::default();
        assert!(b.pin(r"C:\Dev\X"));
        assert!(!b.pin(r"c:\dev\x"));
        assert!(b.is_favorite(r"c:\DEV\x"));
        assert!(b.unpin(r"C:\dev\X"));
    }

    #[test]
    fn json_ida_y_vuelta_y_lectura_tolerante() {
        let mut b = FolderBook::default();
        b.pin("/home/ñandú x");
        b.touch("/home/a", 5);
        assert_eq!(FolderBook::parse(&b.to_json()), Parsed::Ok(b));
        let raw = br#"{"version":1,"favorites":[{"path":"/ok"},{"path":"relativa"},{"x":1},{"path":3},{"path":"/ok"}],
          "recents":[{"path":"/a","at_ms":1},{"path":"/b","at_ms":9},{"path":"nada"},{"path":"/a","at_ms":5}], "extra": true}"#;
        let Parsed::Ok(p) = FolderBook::parse(raw) else {
            panic!()
        };
        assert_eq!(p.favorites, vec![Favorite { path: "/ok".into() }]);
        let rs: Vec<_> = p
            .recents
            .iter()
            .map(|r| (r.path.as_str(), r.at_ms))
            .collect();
        assert_eq!(rs, [("/b", 9), ("/a", 5)]);
        assert_eq!(FolderBook::parse(b"no json"), Parsed::Bad);
        assert_eq!(FolderBook::parse(b"[]"), Parsed::Bad);
        assert_eq!(
            FolderBook::parse(br#"{"version":2,"recents":[]}"#),
            Parsed::Newer
        );
        assert_eq!(FolderBook::parse(br#"{"favorites":[]}"#), Parsed::Bad);
        let muchas: String = (0..40)
            .map(|i| format!(r#"{{"path":"/p{i}","at_ms":{i}}}"#))
            .collect::<Vec<_>>()
            .join(",");
        let Parsed::Ok(p) =
            FolderBook::parse(format!(r#"{{"version":1,"recents":[{muchas}]}}"#).as_bytes())
        else {
            panic!()
        };
        assert_eq!(p.recents.len(), MAX_RECENTS);
        assert_eq!(p.recents[0].path, "/p39");
    }

    #[test]
    fn store_persiste_y_recarga() {
        let d = tmp("persist");
        let s = FolderStore::open(&d);
        s.touch("/home/a");
        s.touch("/home/b");
        s.touch("/home/a");
        s.pin("/home/b");
        s.flush();
        let snap = FolderStore::open(&d).snapshot();
        assert_eq!(
            snap.recents
                .iter()
                .map(|r| r.path.as_str())
                .collect::<Vec<_>>(),
            ["/home/a", "/home/b"]
        );
        assert_eq!(snap.favorites.len(), 1);
        assert!(!d.join("folders.json.tmp").exists());
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn corrupto_pasa_a_bad_y_arranca_vacio() {
        let d = tmp("bad");
        std::fs::write(d.join(FILE), b"{truncado").unwrap();
        let s = FolderStore::open(&d);
        assert_eq!(s.snapshot(), FolderBook::default());
        assert!(!s.read_only());
        assert!(d.join("folders.json.bad").exists() && !d.join(FILE).exists());
        s.touch("/home/a");
        s.flush();
        assert_eq!(FolderStore::open(&d).snapshot().recents.len(), 1);
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn version_mayor_se_ignora_sin_sobrescribir() {
        let d = tmp("newer");
        let orig = br#"{"version":9,"recents":[{"path":"/x","at_ms":1}],"nuevo":"campo"}"#;
        std::fs::write(d.join(FILE), orig).unwrap();
        let s = FolderStore::open(&d);
        assert!(s.read_only());
        assert_eq!(s.snapshot(), FolderBook::default());
        s.touch("/home/a");
        s.pin("/home/b");
        s.flush();
        assert_eq!(s.snapshot().recents.len(), 1, "en memoria sí");
        assert_eq!(std::fs::read(d.join(FILE)).unwrap(), orig);
        assert!(!d.join("folders.json.bad").exists());
        std::fs::remove_dir_all(&d).ok();
    }

    /// Un corte a mitad de escritura (aquí: el temporal no se puede crear / queda a medias) no toca el fichero válido.
    #[test]
    fn corte_de_escritura_no_trunca_folders_json() {
        let d = tmp("cut");
        let s = FolderStore::open(&d);
        s.touch("/home/a");
        s.flush();
        let bueno = std::fs::read(d.join(FILE)).unwrap();
        // 1) el temporal bloqueado (un directorio con su nombre): la escritura falla y el original queda igual
        std::fs::create_dir(d.join("folders.json.tmp")).unwrap();
        s.touch("/home/b");
        s.flush();
        assert_eq!(std::fs::read(d.join(FILE)).unwrap(), bueno);
        std::fs::remove_dir(d.join("folders.json.tmp")).unwrap();
        // 2) un temporal a medias de un arranque anterior ni se lee ni estorba al siguiente guardado
        std::fs::write(d.join("folders.json.tmp"), b"{\"version\":1,\"rec").unwrap();
        assert_eq!(FolderStore::open(&d).snapshot().recents.len(), 1);
        s.touch("/home/c");
        s.flush();
        let n = FolderStore::open(&d).snapshot();
        assert_eq!(
            n.recents
                .iter()
                .map(|r| r.path.as_str())
                .collect::<Vec<_>>(),
            ["/home/c", "/home/b", "/home/a"]
        );
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn rafaga_de_toques_se_fusiona_y_termina_coherente() {
        let d = tmp("burst");
        let s = FolderStore::open(&d);
        for i in 0..200 {
            s.touch(&format!("/home/p{}", i % 13));
        }
        s.flush();
        assert_eq!(FolderStore::open(&d).snapshot(), s.snapshot());
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn existencia_un_solo_lote_con_cache() {
        let mut c = ExistCache::default();
        let t0 = Instant::now();
        let llamadas = Cell::new(0);
        let ps: Vec<String> = [
            "/home/a",
            "/home/b",
            r"\\wsl$\Ubuntu\home\a",
            "relativa",
            "/home/a",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let r = c.check(
            &ps,
            t0,
            false,
            |_| unreachable!(),
            |k| {
                llamadas.set(llamadas.get() + 1);
                assert_eq!(k, ["/home/a", "/home/b"], "sin duplicados ni inválidas");
                Some(vec![true, false])
            },
        );
        assert_eq!(r, [true, false, true, false, true]);
        assert_eq!(llamadas.get(), 1);
        // dentro de 30 s: caché, sin lote
        let r = c.check(
            &ps,
            t0 + Duration::from_secs(29),
            false,
            |_| unreachable!(),
            |_| panic!("no debe consultar"),
        );
        assert_eq!(r, [true, false, true, false, true]);
        // pasados 30 s: otro lote
        let r = c.check(
            &ps[..2],
            t0 + Duration::from_secs(31),
            false,
            |_| unreachable!(),
            |_| Some(vec![false, true]),
        );
        assert_eq!(r, [false, true]);
    }

    #[test]
    fn existencia_windows_aparte_y_fallo_del_lote_no_atenua() {
        let mut c = ExistCache::default();
        let t0 = Instant::now();
        let r = c.check(
            &[r"C:\Hay".into(), r"D:\NoHay".into(), "/home/a".into()],
            t0,
            true,
            |k| k == "/mnt/c/hay",
            |_| None,
        );
        assert_eq!(r, [true, false, true]); // lote fallido => se da por existente
                                            // lo fallido no se cachea: el siguiente intento consulta de nuevo
        let r = c.check(
            &["/home/a".into()],
            t0,
            true,
            |_| unreachable!(),
            |_| Some(vec![false]),
        );
        assert_eq!(r, [false]);
        // sin win_dirs (WSL puro) las de unidad también van al lote
        let mut c = ExistCache::default();
        let r = c.check(
            &[r"C:\Hay".into()],
            t0,
            false,
            |_| unreachable!(),
            |k| {
                assert_eq!(k, ["/mnt/c/hay"]);
                Some(vec![true])
            },
        );
        assert_eq!(r, [true]);
    }

    #[test]
    fn parse_batch_exige_una_linea_valida_por_ruta() {
        assert_eq!(parse_batch("1\n0\r\n1\n", 3), Some(vec![true, false, true]));
        assert_eq!(parse_batch("1\n", 2), None);
        assert_eq!(parse_batch("1\nbash: error\n", 2), None);
        assert_eq!(parse_batch("", 0), Some(vec![]));
    }

    /// El guion real con `sh` local: las rutas hostiles viajan como argv y no ejecutan nada.
    #[cfg(unix)]
    #[test]
    fn lote_real_con_rutas_hostiles_no_ejecuta_nada() {
        let d = tmp("hostile");
        let root = d.to_string_lossy().to_string();
        let names = [
            "con espacio",
            "q\"uo",
            "s'q",
            "$(touch PWN1)",
            "`touch PWN2`",
            "ñandú",
            "semi;colon",
            "back\\slash",
            "$HOME",
            "-n",
            "glob*",
        ];
        let mut keys = vec![];
        for n in names {
            let p = format!("{root}/{n}");
            std::fs::create_dir_all(&p).unwrap();
            keys.push(p);
        }
        keys.push(format!("{root}/no existe $(touch PWN3)"));
        let argv = batch_argv(&keys);
        let o = std::process::Command::new(&argv[0])
            .args(&argv[1..])
            .current_dir(&d)
            .output()
            .unwrap();
        let got = parse_batch(&String::from_utf8_lossy(&o.stdout), keys.len())
            .expect("una línea por ruta");
        let mut want = vec![true; names.len()];
        want.push(false);
        assert_eq!(got, want);
        for f in ["PWN1", "PWN2", "PWN3"] {
            assert!(
                !d.join(f).exists() && !Path::new(f).exists(),
                "{f} creado: inyección"
            );
        }
        std::fs::remove_dir_all(&d).ok();
    }
}
