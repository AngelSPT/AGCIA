//! Story 140 (FR-96): modelo puro (sin gpui) del panel «Buscar»: lectura de los filtros incluir/excluir, control de la búsqueda
//! en curso (generaciones: lanzar otra o cancelar descarta lo que aún llegue de la anterior), filas planas agrupadas por
//! archivo (con grupos plegables), recorte de fragmentos y ruta completa de un resultado.
use crate::gsearch::{FileHits, SearchEnd, SearchError, SearchEvent, SearchQuery, SearchResults};
use agm_proto::{SearchHit, SEARCH_MAX_RESULTS};
use std::collections::HashSet;
use std::time::Duration;

/// Temporizador de seguridad: si el motor no cierra la búsqueda en este plazo (helper colgado sin morir) la UI la da por
/// terminada con un aviso. El recorrido propio ya se limita a 5 s (S311), así que esto solo salta ante un fallo.
pub const SAFETY_TIMEOUT: Duration = Duration::from_secs(30);

/// Filtros «incluir»/«excluir»: globs separados por coma o salto de línea; se descartan los vacíos y se recortan espacios.
pub fn parse_globs(s: &str) -> Vec<String> {
    s.split([',', '\n'])
        .map(str::trim)
        .filter(|g| !g.is_empty())
        .map(str::to_string)
        .collect()
}

/// Consulta a partir de los campos de la vista.
pub fn build_query(
    pattern: &str,
    regex: bool,
    case_sensitive: bool,
    whole_word: bool,
    include: &str,
    exclude: &str,
) -> SearchQuery {
    SearchQuery {
        pattern: pattern.to_string(),
        regex,
        case_sensitive,
        whole_word,
        include: parse_globs(include),
        exclude: parse_globs(exclude),
        max: 0,
    }
}

/// Ruta completa de un resultado (`rel` viene con `/`): raíz WSL (POSIX) o de Windows (`\`).
pub fn full_path(root: &str, rel: &str, windows: bool) -> String {
    if windows {
        let r = root.trim_end_matches(['\\', '/']);
        format!("{r}\\{}", rel.replace('/', "\\"))
    } else {
        let r = root.trim_end_matches('/');
        format!("{r}/{rel}")
    }
}

/// Estado de la búsqueda de la vista. Cada lanzamiento abre una generación nueva; cancelar, expirar o lanzar otra la
/// invalidan y los eventos con una generación vieja se descartan (`apply` devuelve `false`).
#[derive(Debug, Default)]
pub struct SearchTracker {
    gen: u64,
    running: bool,
    pub results: SearchResults,
    /// Aviso accionable o error de la última búsqueda.
    pub notice: Option<String>,
}

impl SearchTracker {
    /// Empieza una búsqueda nueva: limpia los resultados y devuelve su generación.
    pub fn start(&mut self) -> u64 {
        self.gen += 1;
        self.running = true;
        self.results = SearchResults::default();
        self.notice = None;
        self.gen
    }
    pub fn generation(&self) -> u64 {
        self.gen
    }
    pub fn running(&self) -> bool {
        self.running
    }
    /// Aplica un evento de la generación `gen`. `false` = obsoleto (de una búsqueda anterior, cancelada o ya cerrada).
    pub fn apply(&mut self, gen: u64, ev: SearchEvent) -> bool {
        if gen != self.gen || !self.running {
            return false;
        }
        match &ev {
            SearchEvent::Done(_) => self.running = false,
            SearchEvent::Error(e) => {
                self.running = false;
                self.notice = Some(error_text(e));
            }
            SearchEvent::Hits(_) => {}
        }
        self.results.apply(ev);
        true
    }
    /// Cancela: conserva lo recibido, deja de aceptar eventos y marca el cierre como cancelado.
    pub fn cancel(&mut self) {
        if self.running {
            self.finish(None);
        }
    }
    /// Expira el temporizador de seguridad: igual que cancelar, con aviso.
    pub fn expire(&mut self) {
        if self.running {
            self.finish(Some(
                "La búsqueda no respondió a tiempo y se detuvo; se conservan los resultados recibidos"
                    .into(),
            ));
        }
    }
    fn finish(&mut self, notice: Option<String>) {
        self.gen += 1; // lo que aún llegue de la anterior es obsoleto
        self.running = false;
        self.notice = notice;
        self.results.end = Some(SearchEnd {
            truncated: false,
            cancelled: true,
            engine: String::new(),
        });
    }
    /// Línea de estado: contadores y avisos (tope, cancelada).
    pub fn status(&self) -> String {
        let (n, f) = (self.results.total, self.results.groups.len());
        let counts = format!(
            "{n} {} en {f} {}",
            if n == 1 {
                "coincidencia"
            } else {
                "coincidencias"
            },
            if f == 1 { "archivo" } else { "archivos" }
        );
        if self.running {
            return format!("Buscando… {counts}");
        }
        if let Some(m) = &self.notice {
            return m.clone();
        }
        match &self.results.end {
            Some(e) if e.cancelled => format!("Cancelada · {counts}"),
            Some(e) if e.truncated => format!(
                "{counts} · mostrando solo las primeras {SEARCH_MAX_RESULTS}: afina la búsqueda"
            ),
            Some(_) => counts,
            None => String::new(),
        }
    }
}

/// Texto del error de una búsqueda (el de falta de feature es el accionable de la story 137).
pub fn error_text(e: &SearchError) -> String {
    e.to_string()
}

/// Fila plana de la lista: cabecera de archivo o coincidencia (índices a `SearchResults::groups`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    File { group: usize },
    Hit { group: usize, hit: usize },
}

/// Filas visibles: cada archivo con sus coincidencias salvo los plegados.
pub fn rows(groups: &[FileHits], collapsed: &HashSet<String>) -> Vec<Row> {
    let mut v = vec![];
    for (g, fh) in groups.iter().enumerate() {
        v.push(Row::File { group: g });
        if !collapsed.contains(&fh.path) {
            v.extend((0..fh.hits.len()).map(|hit| Row::Hit { group: g, hit }));
        }
    }
    v
}

/// Mueve la selección `d` filas (acotada); sin selección previa, la primera o la última según el sentido.
pub fn step_sel(cur: Option<usize>, d: isize, len: usize) -> Option<usize> {
    if len == 0 {
        return None;
    }
    Some(match cur {
        None => {
            if d >= 0 {
                0
            } else {
                len - 1
            }
        }
        Some(c) => (c as isize + d).clamp(0, len as isize - 1) as usize,
    })
}

/// Fragmento mostrable de una coincidencia: sin sangría, recortado a `max` caracteres alrededor de la coincidencia (con `…`)
/// y con el rango (en caracteres del fragmento) a resaltar.
pub fn snippet(h: &SearchHit, max: usize) -> (String, std::ops::Range<usize>) {
    let chars: Vec<char> = h.text.chars().collect();
    let start0 = (h.col as usize).min(chars.len());
    let end0 = (start0 + (h.len as usize).max(1)).min(chars.len());
    let lead = chars
        .iter()
        .take_while(|c| c.is_whitespace())
        .count()
        .min(start0);
    // ventana: empieza tras la sangría, o más tarde si la coincidencia no cabe
    let mut from = lead;
    if end0.saturating_sub(from) + 8 > max {
        from = start0.saturating_sub(max / 4).max(lead);
    }
    let to = (from + max).min(chars.len());
    let mut s = String::new();
    let mut off = 0;
    if from > lead {
        s.push('…');
        off = 1;
    }
    s.extend(&chars[from..to]);
    if to < chars.len() {
        s.push('…');
    }
    let n = s.chars().count();
    let a = (start0.saturating_sub(from) + off).min(n);
    let b = (end0.min(to).saturating_sub(from) + off).clamp(a, n);
    (s, a..b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gsearch::group_by_file;
    use std::prelude::v1::test;

    fn hit(p: &str, l: u32, col: u32, len: u32, text: &str) -> SearchHit {
        SearchHit {
            path: p.into(),
            line: l,
            col,
            len,
            text: text.into(),
        }
    }
    fn h1(p: &str, l: u32) -> SearchHit {
        hit(p, l, 0, 1, "x")
    }

    #[test]
    fn globs_separados_por_coma_o_salto() {
        assert_eq!(
            parse_globs(" *.rs, src/** ,,\n!x \n"),
            vec!["*.rs", "src/**", "!x"]
        );
        assert!(parse_globs("  ,, ").is_empty());
    }

    #[test]
    fn consulta_desde_los_campos() {
        let q = build_query("foo", true, false, true, "*.rs", "target, *.lock");
        assert!(q.regex && !q.case_sensitive && q.whole_word);
        assert_eq!(q.include, vec!["*.rs"]);
        assert_eq!(q.exclude, vec!["target", "*.lock"]);
    }

    #[test]
    fn ruta_completa_posix_y_windows() {
        assert_eq!(
            full_path("/home/a/p/", "src/m.rs", false),
            "/home/a/p/src/m.rs"
        );
        assert_eq!(
            full_path("C:\\x\\p", "src/m.rs", true),
            "C:\\x\\p\\src\\m.rs"
        );
    }

    #[test]
    fn obsoletos_se_descartan_al_lanzar_otra() {
        let mut t = SearchTracker::default();
        let g1 = t.start();
        assert!(t.apply(g1, SearchEvent::Hits(vec![h1("a", 1)])));
        let g2 = t.start();
        assert_ne!(g1, g2);
        // un lote tardío de la primera no se cuela
        assert!(!t.apply(g1, SearchEvent::Hits(vec![h1("zzz", 1)])));
        assert!(!t.apply(g1, SearchEvent::Done(SearchEnd::default())));
        assert!(t.running());
        assert_eq!(t.results.total, 0);
        assert!(t.apply(g2, SearchEvent::Hits(vec![h1("b", 2)])));
        assert!(t.apply(g2, SearchEvent::Done(SearchEnd::default())));
        assert!(!t.running());
        assert_eq!(t.results.groups[0].path, "b");
    }

    #[test]
    fn cancelar_conserva_lo_recibido_y_se_detiene() {
        let mut t = SearchTracker::default();
        let g = t.start();
        t.apply(g, SearchEvent::Hits(vec![h1("a", 1), h1("a", 2)]));
        t.cancel();
        assert!(!t.running());
        assert_eq!(t.results.total, 2);
        assert!(t.results.end.as_ref().unwrap().cancelled);
        // lo que llegue después (lotes o el cierre del helper) se ignora
        assert!(!t.apply(g, SearchEvent::Hits(vec![h1("b", 1)])));
        let done = SearchEnd {
            cancelled: true,
            ..Default::default()
        };
        assert!(!t.apply(g, SearchEvent::Done(done)));
        assert_eq!(t.results.total, 2);
        assert!(t.status().starts_with("Cancelada"));
        t.cancel(); // idempotente
    }

    #[test]
    fn temporizador_de_seguridad_avisa_y_conserva() {
        let mut t = SearchTracker::default();
        let g = t.start();
        t.apply(g, SearchEvent::Hits(vec![h1("a", 1)]));
        t.expire();
        assert!(!t.running());
        assert_eq!(t.results.total, 1);
        assert!(t.status().contains("no respondió"));
        t.expire(); // sin búsqueda en curso no hace nada
        assert!(t.status().contains("no respondió"));
    }

    #[test]
    fn error_y_aviso_del_helper_antiguo() {
        let mut t = SearchTracker::default();
        let g = t.start();
        assert!(t.apply(g, SearchEvent::Error(SearchError::NeedsHelperUpdate)));
        assert!(!t.running());
        assert!(t.status().contains("actualizar el helper"));
    }

    #[test]
    fn estado_con_tope_y_conteo() {
        let mut t = SearchTracker::default();
        let g = t.start();
        t.apply(g, SearchEvent::Hits(vec![h1("a", 1)]));
        assert!(t
            .status()
            .starts_with("Buscando… 1 coincidencia en 1 archivo"));
        let end = SearchEnd {
            truncated: true,
            ..Default::default()
        };
        t.apply(g, SearchEvent::Done(end));
        assert!(t.status().contains("5000"), "{}", t.status());
    }

    #[test]
    fn filas_agrupadas_y_plegado() {
        let g = group_by_file(&[h1("a", 1), h1("b", 1), h1("a", 2)]);
        let mut col = HashSet::new();
        assert_eq!(
            rows(&g, &col),
            vec![
                Row::File { group: 0 },
                Row::Hit { group: 0, hit: 0 },
                Row::Hit { group: 0, hit: 1 },
                Row::File { group: 1 },
                Row::Hit { group: 1, hit: 0 },
            ]
        );
        col.insert("a".to_string());
        assert_eq!(rows(&g, &col).len(), 3);
    }

    #[test]
    fn seleccion_acotada() {
        assert_eq!(step_sel(None, 1, 0), None);
        assert_eq!(step_sel(None, 1, 5), Some(0));
        assert_eq!(step_sel(None, -1, 5), Some(4));
        assert_eq!(step_sel(Some(4), 1, 5), Some(4));
        assert_eq!(step_sel(Some(0), -1, 5), Some(0));
        assert_eq!(step_sel(Some(2), 1, 5), Some(3));
    }

    fn marked(s: &str, r: std::ops::Range<usize>) -> String {
        s.chars().skip(r.start).take(r.len()).collect()
    }

    #[test]
    fn fragmento_quita_sangria_y_marca() {
        let (s, r) = snippet(&hit("a", 1, 8, 3, "    let foo = 1;"), 80);
        assert_eq!(s, "let foo = 1;");
        assert_eq!(marked(&s, r), "foo");
    }

    #[test]
    fn fragmento_largo_se_recorta_alrededor() {
        let text = format!("{}NEEDLE{}", "a".repeat(200), "b".repeat(200));
        let (s, r) = snippet(&hit("a", 1, 200, 6, &text), 60);
        assert!(s.chars().count() <= 62, "{}", s.chars().count());
        assert!(s.starts_with('…') && s.ends_with('…'));
        assert_eq!(marked(&s, r), "NEEDLE");
    }

    #[test]
    fn fragmento_unicode_y_limites() {
        let (s, r) = snippet(&hit("a", 1, 2, 2, "ñañaña"), 80);
        assert_eq!(marked(&s, r), "ña");
        // col fuera de rango no entra en pánico
        let (s, r) = snippet(&hit("a", 1, 99, 5, "corto"), 80);
        assert_eq!(s, "corto");
        assert!(r.start <= r.end && r.end <= 5);
        let (s, _) = snippet(&hit("a", 1, 0, 0, ""), 80);
        assert_eq!(s, "");
    }
}
