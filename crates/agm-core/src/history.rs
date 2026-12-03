//! Story 153 (v1.9, FR-105, S327/S328): modelo puro del historial de sesiones de Claude de una carpeta.
//!
//! El helper (`op:"history"`, story 149) devuelve metadatos (`TranscriptSession`); aquí se filtra por texto y fecha, se ordena
//! por mtime descendente y se decide el estado vacío. Nada de E/S ni de gpui. Privacidad (architecture §18, R100): el título
//! solo vive en memoria; este módulo no registra ni persiste contenido de sesiones.
use agm_proto::{TranscriptReq, TranscriptSession, TRANSCRIPT_MAX_COUNT, TRANSCRIPT_OP_HISTORY};

/// Texto cuando el helper no declara `transcripts` (error no fatal).
pub const HELPER_OUTDATED: &str = "requiere actualizar el helper";

/// `[0-9A-Za-z_-]{1,64}` (R103, FR-47 AC3): único id aceptado para reanudar o contar.
pub fn valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Argv de primer arranque para reanudar (`["--resume", id]`); `None` si el id no es válido (no se genera ninguna línea).
pub fn resume_args(id: &str) -> Option<Vec<String>> {
    valid_id(id).then(|| vec!["--resume".to_string(), id.to_string()])
}

/// Petición `history` para `cwd`; `limit` 0 = el del helper (500). Descarta ids de `count` no válidos y limita a 100.
pub fn request(cwd: &str, limit: u32, count: &[String]) -> TranscriptReq {
    TranscriptReq {
        op: TRANSCRIPT_OP_HISTORY.into(),
        cwd: Some(cwd.to_string()),
        limit: (limit > 0).then_some(limit),
        count: count
            .iter()
            .filter(|i| valid_id(i))
            .take(TRANSCRIPT_MAX_COUNT)
            .cloned()
            .collect(),
        ..Default::default()
    }
}

/// Filtro del historial: texto (sin distinguir mayúsculas, sobre título e id) y rango de mtime en segundos Unix (ambos inclusivos).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Filter {
    pub text: String,
    pub from: Option<u64>,
    pub to: Option<u64>,
}

impl Filter {
    fn matches(&self, s: &TranscriptSession) -> bool {
        if self.from.is_some_and(|f| s.mtime < f) || self.to.is_some_and(|t| s.mtime > t) {
            return false;
        }
        let q = self.text.trim().to_lowercase();
        q.is_empty()
            || s.id.to_lowercase().contains(&q)
            || s.title
                .as_deref()
                .is_some_and(|t| t.to_lowercase().contains(&q))
    }
}

/// Sesiones que pasan el filtro, por mtime descendente (empate: id ascendente, determinista).
pub fn apply<'a>(sessions: &'a [TranscriptSession], f: &Filter) -> Vec<&'a TranscriptSession> {
    let mut v: Vec<_> = sessions.iter().filter(|s| f.matches(s)).collect();
    v.sort_by(|a, b| b.mtime.cmp(&a.mtime).then_with(|| a.id.cmp(&b.id)));
    v
}

/// Qué muestra la lista (AC4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum View {
    /// La carpeta no tiene sesiones.
    Empty,
    /// Hay sesiones pero el filtro no deja ninguna.
    NoMatches,
    /// Ids a mostrar, en orden.
    Items(Vec<String>),
}

pub fn view(sessions: &[TranscriptSession], f: &Filter) -> View {
    if sessions.is_empty() {
        return View::Empty;
    }
    let v = apply(sessions, f);
    if v.is_empty() {
        View::NoMatches
    } else {
        View::Items(v.into_iter().map(|s| s.id.clone()).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ses(n: u64) -> Vec<TranscriptSession> {
        (0..n)
            .map(|i| TranscriptSession {
                id: format!("sess-{i:03}"),
                title: Some(if i % 2 == 0 {
                    format!("Arreglar bug {i}")
                } else {
                    format!("Refactor {i}")
                }),
                mtime: 1_000 + (i * 7919) % 200,
                size: 10,
                ..Default::default()
            })
            .collect()
    }

    fn f(text: &str) -> Filter {
        Filter {
            text: text.into(),
            ..Default::default()
        }
    }

    #[test]
    fn doscientas_sesiones_filtran_y_ordenan() {
        let s = ses(200);
        let todas = apply(&s, &Filter::default());
        assert_eq!(todas.len(), 200);
        assert!(todas.windows(2).all(|w| w[0].mtime >= w[1].mtime));
        let r = apply(&s, &f("  BUG "));
        assert_eq!(r.len(), 100);
        assert!(r.iter().all(|x| x.title.as_ref().unwrap().contains("bug")));
        let rango = Filter {
            from: Some(1_050),
            to: Some(1_100),
            ..Default::default()
        };
        let r = apply(&s, &rango);
        assert!(!r.is_empty() && r.iter().all(|x| (1_050..=1_100).contains(&x.mtime)));
        let mix = Filter {
            text: "refactor".into(),
            ..rango
        };
        let r = apply(&s, &mix);
        assert!(!r.is_empty());
        assert!(r
            .iter()
            .all(|x| x.title.as_ref().unwrap().starts_with("Refactor")));
        let sin = [TranscriptSession {
            id: "abc-9".into(),
            mtime: 5,
            ..Default::default()
        }];
        assert_eq!(apply(&sin, &f("C-9")).len(), 1);
        assert!(apply(&sin, &f("zzz")).is_empty());
    }

    #[test]
    fn empate_de_mtime_es_determinista() {
        let mk = |id: &str| TranscriptSession {
            id: id.into(),
            mtime: 9,
            ..Default::default()
        };
        let s = [mk("b"), mk("a"), mk("c")];
        let ids: Vec<_> = apply(&s, &Filter::default())
            .iter()
            .map(|x| x.id.clone())
            .collect();
        assert_eq!(ids, ["a", "b", "c"]);
    }

    #[test]
    fn estado_vacio_y_sin_coincidencias() {
        assert_eq!(view(&[], &Filter::default()), View::Empty);
        assert_eq!(view(&[], &f("x")), View::Empty);
        let s = ses(3);
        assert_eq!(view(&s, &f("nada")), View::NoMatches);
        assert!(matches!(view(&s, &Filter::default()), View::Items(v) if v.len() == 3));
    }

    #[test]
    fn ids_hostiles_se_rechazan() {
        let largo = "a".repeat(65);
        for bad in [
            "abc'; rm -rf ~",
            "../x",
            "",
            "a b",
            "a/b",
            "a\nb",
            "ñ",
            &largo,
            "$(id)",
            "a;b",
        ] {
            assert!(!valid_id(bad), "{bad:?}");
            assert!(resume_args(bad).is_none(), "{bad:?}");
        }
        let max = "a".repeat(64);
        for ok in ["abc", "A-1_z", &max, "0a1b2c3d-4e5f-6789-abcd-ef0123456789"] {
            assert!(valid_id(ok), "{ok}");
        }
        assert_eq!(resume_args("abc-1").unwrap(), ["--resume", "abc-1"]);
        // ningún id hostil produce línea de lanzamiento
        let linea =
            resume_args("abc'; rm -rf ~").map(|a| crate::recover::launch_line("claude", false, &a));
        assert!(linea.is_none());
    }

    #[test]
    fn la_peticion_filtra_ids_y_topes() {
        let ids: Vec<String> = (0..150)
            .map(|i| format!("id{i}"))
            .chain(["a'b".into()])
            .collect();
        let r = request("/home/u/p", 0, &ids);
        assert_eq!(r.op, "history");
        assert_eq!(r.cwd.as_deref(), Some("/home/u/p"));
        assert_eq!(r.limit, None);
        assert_eq!(r.count.len(), 100);
        assert!(r.count.iter().all(|i| valid_id(i)));
        assert_eq!(request("/x", 50, &[]).limit, Some(50));
    }
}
