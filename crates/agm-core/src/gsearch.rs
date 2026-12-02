//! Story 137 (FR-96, S311/S312): búsqueda global en el cliente. Sin gpui. Lanza una búsqueda contra el helper (feature `search`,
//! proyectos WSL) o en proceso con el mismo motor (`agm_tree::grep`, proyectos Windows: un hilo con `AtomicBool` de
//! cancelación) y entrega eventos en streaming; `group_by_file` agrupa los resultados por archivo para la vista.
use crate::helper_client::HelperClient;
use agm_proto::{Msg, SearchHit, SearchReq, SEARCH_MAX_RESULTS};
use agm_tree::grep::{self, GrepOpts};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;

/// Consulta del usuario (independiente del origen de la búsqueda).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchQuery {
    pub pattern: String,
    pub regex: bool,
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub include: Vec<String>,
    pub exclude: Vec<String>,
    /// 0 = tope por defecto (5 000).
    pub max: u32,
}

/// Error tipificado de una búsqueda.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchError {
    /// El helper no declara `search`: hay que reinstalarlo (la UI muestra el aviso y no rompe).
    NeedsHelperUpdate,
    /// Patrón vacío o que no compila, o raíz inexistente.
    Invalid(String),
    /// Fallo de E/S o error devuelto por el helper.
    Failed(String),
}
impl std::fmt::Display for SearchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SearchError::NeedsHelperUpdate => write!(
                f,
                "Buscar requiere actualizar el helper: reinstálalo con scripts/install-helper.sh"
            ),
            SearchError::Invalid(m) => write!(f, "búsqueda no válida: {m}"),
            SearchError::Failed(m) => write!(f, "búsqueda fallida: {m}"),
        }
    }
}
impl std::error::Error for SearchError {}

/// Cómo terminó una búsqueda.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchEnd {
    pub truncated: bool,
    pub cancelled: bool,
    /// `rg` o `walk` (vacío si el helper no lo informó).
    pub engine: String,
}

/// Evento de una búsqueda en curso (en orden de llegada).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchEvent {
    Hits(Vec<SearchHit>),
    Done(SearchEnd),
    Error(SearchError),
}

impl SearchQuery {
    pub fn to_req(&self, root: &str) -> SearchReq {
        SearchReq {
            root: root.into(),
            pattern: self.pattern.clone(),
            regex: self.regex,
            case_sensitive: self.case_sensitive,
            whole_word: self.whole_word,
            include: self.include.clone(),
            exclude: self.exclude.clone(),
            max: self.max,
        }
    }
}

/// Traduce un mensaje del helper de la búsqueda `id` a eventos (coincidencias y, si vienen juntas, el cierre); vacío si el
/// mensaje no le corresponde.
pub fn events_from_msg(id: u32, m: &Msg) -> Vec<SearchEvent> {
    match m {
        Msg::SearchData { id: i, data } if *i == id => {
            let mut v = vec![];
            if !data.hits.is_empty() {
                v.push(SearchEvent::Hits(data.hits.clone()));
            }
            if data.done {
                v.push(SearchEvent::Done(SearchEnd {
                    truncated: data.truncated,
                    cancelled: data.cancelled,
                    engine: data.engine.clone(),
                }));
            }
            v
        }
        Msg::Error {
            id: i,
            message,
            code,
        } if *i == id => vec![SearchEvent::Error(
            if code.as_deref() == Some(agm_proto::CODE_BADREQ) {
                SearchError::Invalid(message.clone())
            } else {
                SearchError::Failed(message.clone())
            },
        )],
        _ => vec![],
    }
}

/// Lanza la búsqueda en el helper; devuelve el id (los `SearchData` llegan por `client.rx`; úsese [`events_from_msg`]).
pub fn start_helper<W: Write>(
    client: &mut HelperClient<W>,
    root: &str,
    q: &SearchQuery,
) -> Result<u32, SearchError> {
    if q.pattern.is_empty() {
        return Err(SearchError::Invalid("patrón vacío".into()));
    }
    if !client.has_search() {
        return Err(SearchError::NeedsHelperUpdate);
    }
    client
        .search(&q.to_req(root))
        .map_err(|e| SearchError::Failed(e.to_string()))
}

/// Búsqueda local en curso (proyectos Windows): el mismo motor en un hilo.
pub struct LocalSearch {
    cancel: Arc<AtomicBool>,
}
impl LocalSearch {
    /// Lanza el hilo; los eventos van a `tx` (siempre termina con `Done` o `Error`). `Err` solo si el patrón es vacío.
    pub fn start(
        root: impl Into<PathBuf>,
        q: &SearchQuery,
        tx: Sender<SearchEvent>,
    ) -> Result<LocalSearch, SearchError> {
        if q.pattern.is_empty() {
            return Err(SearchError::Invalid("patrón vacío".into()));
        }
        let mut o = GrepOpts::new(root, q.pattern.clone());
        o.regex = q.regex;
        o.case_sensitive = q.case_sensitive;
        o.whole_word = q.whole_word;
        o.include = q.include.clone();
        o.exclude = q.exclude.clone();
        if q.max > 0 {
            o.max_results = (q.max as usize).min(SEARCH_MAX_RESULTS);
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let c = cancel.clone();
        std::thread::Builder::new()
            .name("agm-gsearch".into())
            .spawn(move || {
                let txh = tx.clone();
                let r = grep::run(&o, &c, &mut |hits| {
                    let _ = txh.send(SearchEvent::Hits(hits));
                });
                let _ = tx.send(match r {
                    Ok(end) => SearchEvent::Done(SearchEnd {
                        truncated: end.truncated,
                        cancelled: end.cancelled,
                        engine: end.engine.into(),
                    }),
                    Err(m) => SearchEvent::Error(SearchError::Invalid(m)),
                });
            })
            .map_err(|e| SearchError::Failed(e.to_string()))?;
        Ok(LocalSearch { cancel })
    }
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }
}
impl Drop for LocalSearch {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// Coincidencias de un archivo (ruta relativa a la raíz).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileHits {
    pub path: String,
    pub hits: Vec<SearchHit>,
}

/// Agrupa por archivo conservando el orden de primera aparición de cada archivo y el de las coincidencias dentro de él.
pub fn group_by_file(hits: &[SearchHit]) -> Vec<FileHits> {
    let mut out: Vec<FileHits> = vec![];
    let mut idx: std::collections::HashMap<&str, usize> = Default::default();
    for h in hits {
        let i = *idx.entry(h.path.as_str()).or_insert_with(|| {
            out.push(FileHits {
                path: h.path.clone(),
                hits: vec![],
            });
            out.len() - 1
        });
        out[i].hits.push(h.clone());
    }
    out
}

/// Totales (coincidencias, archivos) de una agrupación.
pub fn totals(groups: &[FileHits]) -> (usize, usize) {
    (groups.iter().map(|g| g.hits.len()).sum(), groups.len())
}

/// Acumulador de la vista: añade lotes en streaming y mantiene la agrupación.
#[derive(Debug, Default)]
pub struct SearchResults {
    pub groups: Vec<FileHits>,
    pub total: usize,
    pub end: Option<SearchEnd>,
    pub error: Option<SearchError>,
    index: std::collections::HashMap<String, usize>,
}
impl SearchResults {
    pub fn apply(&mut self, ev: SearchEvent) {
        match ev {
            SearchEvent::Hits(hs) => {
                for h in hs {
                    self.total += 1;
                    if let Some(&i) = self.index.get(&h.path) {
                        self.groups[i].hits.push(h);
                    } else {
                        self.index.insert(h.path.clone(), self.groups.len());
                        self.groups.push(FileHits {
                            path: h.path.clone(),
                            hits: vec![h],
                        });
                    }
                }
            }
            SearchEvent::Done(e) => self.end = Some(e),
            SearchEvent::Error(e) => self.error = Some(e),
        }
    }
    pub fn finished(&self) -> bool {
        self.end.is_some() || self.error.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agm_proto::{
        Frame, HelloOk, SearchData, FEATURE_FSOPS, FEATURE_SEARCH, HELLO_OK, SEARCH_CANCEL,
        SEARCH_REQ,
    };
    use std::sync::mpsc::channel;
    use std::time::{Duration, Instant};

    fn hit(p: &str, l: u32) -> SearchHit {
        SearchHit {
            path: p.into(),
            line: l,
            col: 0,
            len: 1,
            text: "x".into(),
        }
    }
    fn hello(features: &[&str]) -> Vec<u8> {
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
    #[derive(Clone, Default)]
    struct Sink(Arc<std::sync::Mutex<Vec<u8>>>);
    impl Write for Sink {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    fn q(p: &str) -> SearchQuery {
        SearchQuery {
            pattern: p.into(),
            ..Default::default()
        }
    }

    #[test]
    fn group_by_file_conserva_orden_y_totales() {
        let hs = vec![
            hit("b.rs", 3),
            hit("a.rs", 1),
            hit("b.rs", 9),
            hit("a.rs", 2),
            hit("c.rs", 5),
        ];
        let g = group_by_file(&hs);
        let paths: Vec<_> = g.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, ["b.rs", "a.rs", "c.rs"]);
        assert_eq!(g[0].hits.iter().map(|h| h.line).collect::<Vec<_>>(), [3, 9]);
        assert_eq!(g[1].hits.iter().map(|h| h.line).collect::<Vec<_>>(), [1, 2]);
        assert_eq!(totals(&g), (5, 3));
        assert!(group_by_file(&[]).is_empty());
    }

    #[test]
    fn resultados_en_streaming_agrupan_y_cierran() {
        let mut r = SearchResults::default();
        r.apply(SearchEvent::Hits(vec![hit("a", 1), hit("b", 1)]));
        r.apply(SearchEvent::Hits(vec![hit("a", 4)]));
        assert_eq!((r.total, r.groups.len()), (3, 2));
        assert_eq!(r.groups[0].hits.len(), 2);
        assert!(!r.finished());
        r.apply(SearchEvent::Done(SearchEnd::default()));
        assert!(r.finished());
    }

    #[test]
    fn helper_sin_la_feature_da_error_tipificado_y_no_envia_nada() {
        let w = Sink::default();
        let mut c = HelperClient::connect(
            std::io::Cursor::new(hello(&[FEATURE_FSOPS])),
            w.clone(),
            "t",
        )
        .unwrap();
        let n = w.0.lock().unwrap().len();
        let e = start_helper(&mut c, "/p", &q("x")).unwrap_err();
        assert_eq!(e, SearchError::NeedsHelperUpdate);
        assert!(e.to_string().contains("actualizar el helper"));
        c.search_cancel(3).unwrap();
        assert_eq!(w.0.lock().unwrap().len(), n);
        let e = c.search(&q("x").to_req("/p")).unwrap_err();
        assert_eq!(e.kind(), std::io::ErrorKind::Unsupported);
    }

    #[test]
    fn helper_con_la_feature_envia_0x14_y_0x15() {
        let w = Sink::default();
        let mut c = HelperClient::connect(
            std::io::Cursor::new(hello(&[FEATURE_SEARCH])),
            w.clone(),
            "t",
        )
        .unwrap();
        let hello_len = w.0.lock().unwrap().len();
        let mut query = q("fn main");
        query.regex = true;
        let id = start_helper(&mut c, "/p", &query).unwrap();
        c.search_cancel(id).unwrap();
        let bytes = w.0.lock().unwrap()[hello_len..].to_vec();
        let mut cur = &bytes[..];
        let f1 = Frame::read_from(&mut cur).unwrap().unwrap();
        assert_eq!((f1.ty, f1.id), (SEARCH_REQ, id));
        let rq: SearchReq = serde_json::from_slice(&f1.payload).unwrap();
        assert_eq!(
            (rq.root.as_str(), rq.pattern.as_str(), rq.regex),
            ("/p", "fn main", true)
        );
        let f2 = Frame::read_from(&mut cur).unwrap().unwrap();
        assert_eq!(f2.ty, SEARCH_CANCEL);
        assert_eq!(
            serde_json::from_slice::<agm_proto::SearchCancel>(&f2.payload)
                .unwrap()
                .id,
            id
        );
        assert_eq!(
            start_helper(&mut c, "/p", &q("")).unwrap_err(),
            SearchError::Invalid("patrón vacío".into())
        );
    }

    #[test]
    fn mensajes_del_helper_se_traducen_a_eventos() {
        let d = SearchData {
            hits: vec![hit("a", 1)],
            done: true,
            truncated: true,
            engine: "rg".into(),
            ..Default::default()
        };
        let evs = events_from_msg(
            5,
            &Msg::SearchData {
                id: 5,
                data: d.clone(),
            },
        );
        assert_eq!(evs.len(), 2);
        assert!(matches!(&evs[1], SearchEvent::Done(e) if e.truncated && e.engine == "rg"));
        assert!(events_from_msg(6, &Msg::SearchData { id: 5, data: d }).is_empty());
        let e = events_from_msg(
            5,
            &Msg::Error {
                id: 5,
                message: "m".into(),
                code: Some(agm_proto::CODE_BADREQ.into()),
            },
        );
        assert_eq!(
            e,
            vec![SearchEvent::Error(SearchError::Invalid("m".into()))]
        );
    }

    fn proyecto(n: usize) -> PathBuf {
        let d = std::env::temp_dir().join(format!("agm-gsearch-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("src")).unwrap();
        d
    }
    fn recoge(rx: &std::sync::mpsc::Receiver<SearchEvent>) -> SearchResults {
        let mut r = SearchResults::default();
        let t = Instant::now();
        while !r.finished() && t.elapsed() < Duration::from_secs(20) {
            if let Ok(e) = rx.recv_timeout(Duration::from_millis(200)) {
                r.apply(e);
            }
        }
        r
    }

    #[test]
    fn busqueda_local_entrega_resultados_agrupados() {
        let d = proyecto(1);
        std::fs::write(d.join("src/a.rs"), "fn needle() {}\nnada\nneedle2\n").unwrap();
        std::fs::write(d.join("b.txt"), "un Needle\n").unwrap();
        std::fs::create_dir_all(d.join("node_modules")).unwrap();
        std::fs::write(d.join("node_modules/x.js"), "needle\n").unwrap();
        let (tx, rx) = channel();
        let _s = LocalSearch::start(&d, &q("needle"), tx).unwrap();
        let r = recoge(&rx);
        assert!(r.error.is_none(), "{:?}", r.error);
        assert_eq!(r.total, 3, "{:?}", r.groups);
        assert_eq!(r.groups.len(), 2);
        assert!(r.groups.iter().all(|g| !g.path.contains("node_modules")));
        assert!(r
            .groups
            .iter()
            .any(|g| g.path == "src/a.rs" && g.hits.len() == 2));
        assert!(!r.end.unwrap().cancelled);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn busqueda_local_invalida_informa_error() {
        let d = proyecto(2);
        let (tx, rx) = channel();
        let mut query = q("(");
        query.regex = true;
        let _s = LocalSearch::start(&d, &query, tx).unwrap();
        let r = recoge(&rx);
        assert!(matches!(r.error, Some(SearchError::Invalid(_))));
        let (tx, _rx) = channel();
        assert!(LocalSearch::start(&d, &q(""), tx).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn busqueda_local_cancelada_termina_con_cierre() {
        let d = proyecto(3);
        let linea = "xx coincide yy\n".repeat(2000);
        for i in 0..200 {
            std::fs::write(d.join("src").join(format!("f{i}.txt")), &linea).unwrap();
        }
        let (tx, rx) = channel();
        let mut query = q("coincide");
        query.max = 5000;
        let s = LocalSearch::start(&d, &query, tx).unwrap();
        let first = rx.recv_timeout(Duration::from_secs(20)).unwrap();
        assert!(matches!(first, SearchEvent::Hits(_)));
        s.cancel();
        let mut r = SearchResults::default();
        r.apply(first);
        let t = Instant::now();
        while !r.finished() && t.elapsed() < Duration::from_secs(5) {
            if let Ok(e) = rx.recv_timeout(Duration::from_millis(50)) {
                r.apply(e);
            }
        }
        let end = r.end.expect("termina tras cancelar");
        assert!(end.cancelled || end.truncated || r.total <= 5000);
        assert!(r.total <= 5000);
        let _ = std::fs::remove_dir_all(&d);
    }
}
