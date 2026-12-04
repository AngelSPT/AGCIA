//! Story 32 (FR-16, S39): integración `agf`. Lee `PROJECT-STATE.md` de la raíz del proyecto (`ReadFile` del helper
//! en WSL, `fs` en Windows) y extrae `**Feature activa:**`, `**Fase:**` y el recuento de la tabla de Stories por
//! estado. Sin trama nueva: [`AgfMonitor`] se avisa con las rutas de los `FsEvent` que el árbol ya recibe.
//!
//! El parser es tolerante: si faltan los dos campos, o el formato es raro, no hay estado (`None`) ni error. Nunca se
//! escribe en el archivo del usuario.
use crate::diag::LockOk;
use crate::monitor::Event;
use crate::tree::{HelperPool, Root};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Nombre del archivo en la raíz del proyecto.
pub const STATE_FILE: &str = "PROJECT-STATE.md";
/// Tope de lectura: el encabezado y la tabla caben de sobra; un archivo mayor se parsea truncado.
pub const MAX_READ: u64 = 256 * 1024;
/// Silencio tras el último evento antes de releer (el archivo es pequeño; la insignia debe moverse en < 2 s).
pub const DEBOUNCE: Duration = Duration::from_millis(150);
/// Máximo de caracteres de la feature en la insignia.
pub const FEATURE_MAX: usize = 48;

/// Recuento de la tabla de Stories por estado (`pendiente | en-progreso | completada | bloqueada`; el resto en `otras`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StoryCounts {
    pub pendiente: u32,
    pub en_progreso: u32,
    pub completada: u32,
    pub bloqueada: u32,
    pub otras: u32,
}
impl StoryCounts {
    pub fn total(&self) -> u32 {
        self.pendiente + self.en_progreso + self.completada + self.bloqueada + self.otras
    }
}

/// Lo que dice `PROJECT-STATE.md`. Al menos uno de `phase`/`feature` es `Some`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgfState {
    pub feature: Option<String>,
    pub phase: Option<String>,
    pub stories: StoryCounts,
}

impl AgfState {
    /// Texto de la insignia: `fase · feature` (la feature se acorta a [`FEATURE_MAX`] caracteres), o lo que haya.
    pub fn label(&self) -> String {
        match (&self.phase, &self.feature) {
            (Some(p), Some(f)) => format!("{p} · {}", short(f, FEATURE_MAX)),
            (Some(p), None) => p.clone(),
            (None, Some(f)) => short(f, FEATURE_MAX),
            (None, None) => String::new(),
        }
    }
    /// `completadas/total` si la tabla tiene filas.
    pub fn progress(&self) -> Option<String> {
        let t = self.stories.total();
        (t > 0).then(|| format!("{}/{}", self.stories.completada, t))
    }
}

fn short(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let cut: String = s.chars().take(max.saturating_sub(1)).collect();
    format!("{}…", cut.trim_end())
}

/// Valor de un campo `**Nombre:** valor` (o `**Nombre**: valor`, con o sin viñeta) en una línea.
fn field<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let l = line.trim_start();
    let l = l
        .strip_prefix("- ")
        .or_else(|| l.strip_prefix("* "))
        .unwrap_or(l)
        .trim_start();
    let r = l.strip_prefix("**")?.strip_prefix(name)?;
    r.strip_prefix(":**").or_else(|| r.strip_prefix("**:"))
}

/// Limpia un valor: sin espacios, comillas invertidas ni cursivas de borde; vacío o marcador («(ninguna)», «—»,
/// `<...>`) = sin valor.
fn clean(v: &str) -> Option<String> {
    let v = v
        .trim()
        .trim_matches('`')
        .trim_matches('*')
        .trim_matches('_')
        .trim();
    let lower = v.to_lowercase();
    let empty = v.is_empty()
        || matches!(
            lower.as_str(),
            "(ninguna)"
                | "(ninguno)"
                | "ninguna"
                | "ninguno"
                | "—"
                | "-"
                | "n/a"
                | "none"
                | "(none)"
                | "tbd"
        )
        || (v.starts_with('<') && v.ends_with('>'));
    (!empty).then(|| v.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// Celdas de una fila de tabla Markdown (`| a | b |`), sin los bordes.
fn cells(line: &str) -> Option<Vec<&str>> {
    let l = line.trim();
    if !l.starts_with('|') {
        return None;
    }
    Some(l.trim_matches('|').split('|').map(str::trim).collect())
}

fn is_separator(c: &[&str]) -> bool {
    !c.is_empty()
        && c.iter()
            .all(|x| !x.is_empty() && x.chars().all(|ch| matches!(ch, '-' | ':' | ' ')))
}

/// Parser tolerante. `None` si no hay ni fase ni feature (archivo ajeno, vacío o con otro formato).
pub fn parse(text: &str) -> Option<AgfState> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let (mut feature, mut phase) = (None, None);
    let (mut col, mut counts) = (None::<usize>, StoryCounts::default());
    let (mut in_table, mut table_done, mut in_code) = (false, false, false);
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            in_code = !in_code;
            continue;
        }
        if in_code {
            continue;
        }
        if feature.is_none() {
            if let Some(v) = field(line, "Feature activa") {
                feature = clean(v);
            }
        }
        if phase.is_none() {
            if let Some(v) = field(line, "Fase") {
                phase = clean(v);
            }
        }
        if table_done {
            continue;
        }
        match cells(line) {
            // Primera tabla con columna «Estado»: es la de Stories.
            Some(c) if !in_table => {
                if let Some(i) = c.iter().position(|h| h.eq_ignore_ascii_case("estado")) {
                    col = Some(i);
                    in_table = true;
                }
            }
            Some(c) => {
                if is_separator(&c) {
                    continue;
                }
                if let Some(v) = col.and_then(|i| c.get(i)) {
                    match v.trim_matches('`').trim().to_lowercase().as_str() {
                        "pendiente" | "pending" => counts.pendiente += 1,
                        "en-progreso" | "en progreso" | "en_progreso" | "en curso"
                        | "in-progress" | "in progress" | "in_progress" => counts.en_progreso += 1,
                        // «en curso (pausada)» y variantes con nota entre paréntesis.
                        x if x.starts_with("en curso") => counts.en_progreso += 1,
                        "completada" | "completado" | "hecha" | "done" | "completed" => {
                            counts.completada += 1
                        }
                        "bloqueada" | "bloqueado" | "blocked" => counts.bloqueada += 1,
                        _ => counts.otras += 1,
                    }
                }
            }
            // La tabla termina en la primera línea que no es fila.
            None if in_table => {
                in_table = false;
                table_done = true;
            }
            None => {}
        }
    }
    if feature.is_none() && phase.is_none() {
        return None;
    }
    Some(AgfState {
        feature,
        phase,
        stories: counts,
    })
}

/// Lee y parsea `PROJECT-STATE.md` de la raíz. Bloqueante: hilo de fondo. Cualquier fallo (no existe, helper
/// antiguo, no UTF-8…) es `None`: sin insignia y sin error visible.
pub fn read(root: &Root, pool: &HelperPool) -> Option<AgfState> {
    let bytes = match root {
        Root::Wsl { distro, path } => {
            pool.read_file(
                distro,
                &format!("{}/{STATE_FILE}", path.trim_end_matches('/')),
                MAX_READ,
            )
            .ok()?
            .0
        }
        Root::Local { path } => {
            use std::io::Read;
            let mut f = std::fs::File::open(std::path::Path::new(path).join(STATE_FILE)).ok()?;
            let mut v = Vec::new();
            f.by_ref().take(MAX_READ).read_to_end(&mut v).ok()?;
            v
        }
    };
    parse(&String::from_utf8_lossy(&bytes))
}

/// ¿Alguna de `paths` (las de un evento del árbol) puede haber tocado `PROJECT-STATE.md` de la raíz? Coincide la ruta
/// del archivo, o la propia raíz (el sondeo degradado de Windows emite `full` con la raíz, S35: ver §8.4).
pub fn touches_state(root: &Root, paths: &[String]) -> bool {
    let norm = |s: &str| s.replace('\\', "/").trim_end_matches('/').to_string();
    let r = norm(root.path());
    let file = format!("{r}/{STATE_FILE}");
    let same = |a: &str, b: &str| {
        if matches!(root, Root::Local { .. }) {
            a.eq_ignore_ascii_case(b)
        } else {
            a == b
        }
    };
    paths.iter().any(|p| {
        let p = norm(p);
        same(&p, &file) || same(&p, &r)
    })
}

enum Cmd {
    Touch,
    Stop,
}

type Read = dyn Fn() -> Option<AgfState> + Send + Sync;

/// Monitor de `PROJECT-STATE.md` de una carpeta: lee al crearse y, tras cada aviso, con debounce corto. Emite
/// [`Event::Agf`] solo cuando el estado cambia (un proyecto sin `agf` no emite nada). Al soltarlo se detiene el hilo.
pub struct AgfMonitor {
    tx: Sender<Cmd>,
    root: Root,
}

impl AgfMonitor {
    /// Monitor con una lectura arbitraria (tests).
    pub fn spawn_with(
        root: Root,
        read: Arc<Read>,
        sink: Sender<Event>,
        notify: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        let (tx, rx) = channel::<Cmd>();
        let label = root.path().to_string();
        std::thread::spawn(move || {
            let mut last: Option<AgfState> = None;
            let run = |last: &mut Option<AgfState>| -> bool {
                let state = read();
                if *last == state {
                    return true;
                }
                *last = state.clone();
                let ok = sink
                    .send(Event::Agf {
                        root: label.clone(),
                        state,
                    })
                    .is_ok();
                if ok {
                    notify();
                }
                ok
            };
            if !run(&mut last) {
                return;
            }
            loop {
                match rx.recv() {
                    Ok(Cmd::Touch) => {}
                    _ => return,
                }
                let (first, mut quiet) = (Instant::now(), Instant::now());
                loop {
                    let due = (quiet + DEBOUNCE).min(first + Duration::from_secs(1));
                    match rx.recv_timeout(due.saturating_duration_since(Instant::now())) {
                        Ok(Cmd::Touch) => quiet = Instant::now(),
                        Ok(Cmd::Stop) | Err(RecvTimeoutError::Disconnected) => return,
                        Err(RecvTimeoutError::Timeout) => break,
                    }
                }
                if !run(&mut last) {
                    return;
                }
            }
        });
        Self { tx, root }
    }

    /// Monitor de la raíz de una pestaña: `ReadFile` por el helper (WSL) o `fs` (Windows).
    pub fn spawn(
        root: &Root,
        pool: Arc<HelperPool>,
        sink: Sender<Event>,
        notify: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        let r = root.clone();
        Self::spawn_with(
            root.clone(),
            Arc::new(move || read(&r, &pool)),
            sink,
            notify,
        )
    }

    /// Cierre para `tree::spawn_tree_full(.., on_paths)`: relee solo si el evento toca `PROJECT-STATE.md`.
    pub fn on_paths(&self) -> crate::tree::OnPaths {
        let tx = std::sync::Mutex::new(self.tx.clone());
        let root = self.root.clone();
        Arc::new(move |paths: &[String]| {
            if touches_state(&root, paths) {
                let _ = tx.lock_ok().send(Cmd::Touch);
            }
        })
    }
}

impl Drop for AgfMonitor {
    fn drop(&mut self) {
        let _ = self.tx.send(Cmd::Stop);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// El propio `PROJECT-STATE.md` de este repo (formato real del framework `agf`).
    const REAL: &str = include_str!("../../../PROJECT-STATE.md");
    const TEMPLATE: &str = "# Estado del proyecto — x\n\n**Feature activa:** (ninguna)\n**Fase:** idea\n\n## Stories\n\n| # | Story | Estado | Notas |\n|---|-------|--------|-------|\n\n<!-- Estados: pendiente | en-progreso | completada | bloqueada -->\n";

    #[test]
    fn el_estado_real_del_repo() {
        let s = parse(REAL).expect("el PROJECT-STATE.md del repo se entiende");
        // La fase cambia al cerrar cada feature: basta con que sea una fase válida.
        let fase = s.phase.clone().expect("fase");
        assert!(
            [
                "idea",
                "prd",
                "arquitectura",
                "stories",
                "implementacion",
                "qa",
                "completado"
            ]
            .contains(&fase.as_str()),
            "{fase}"
        );
        assert!(
            s.feature.as_deref().unwrap().starts_with("v1"),
            "{:?}",
            s.feature
        );
        let c = &s.stories;
        assert!(c.total() >= 30, "{c:?}");
        // Sin exigir pendientes/en progreso: al cerrar v1 todas las stories pueden estar completadas.
        assert!(c.completada > 20, "{c:?}");
        assert_eq!(c.otras, 0, "{c:?}");
        // El recuento coincide con un conteo independiente de las filas `| NN |`.
        let filas = REAL
            .lines()
            .filter(|l| l.starts_with("| ") && l.chars().nth(2).is_some_and(|c| c.is_ascii_digit()))
            .count() as u32;
        assert_eq!(c.total(), filas);
        assert!(
            s.label().starts_with(&format!("{fase} · v1")),
            "{}",
            s.label()
        );
        assert!(s.label().chars().count() <= fase.len() + 3 + FEATURE_MAX);
    }

    #[test]
    fn plantilla_vacia_ninguna_feature() {
        let s = parse(TEMPLATE).unwrap();
        assert_eq!(
            (s.feature.as_deref(), s.phase.as_deref()),
            (None, Some("idea"))
        );
        assert_eq!(s.stories, StoryCounts::default());
        assert_eq!(s.progress(), None);
    }

    #[test]
    fn recuento_por_estado() {
        let t = "**Feature activa:** login\n**Fase:** qa\n\n| # | Story | Estado | Notas |\n|---|---|---|---|\n| 01 | a | completada | x \\| y |\n| 02 | b | en-progreso | |\n| 03 | c | pendiente | |\n| 04 | d | bloqueada | |\n| 05 | e | rara | |\n\n## Otra\n| Estado |\n|---|\n| pendiente |\n";
        let s = parse(t).unwrap();
        assert_eq!(
            s.stories,
            StoryCounts {
                pendiente: 1,
                en_progreso: 1,
                completada: 1,
                bloqueada: 1,
                otras: 1
            }
        );
        assert_eq!(s.progress().as_deref(), Some("1/5"));
        assert_eq!(s.label(), "qa · login");
    }

    #[test]
    fn malformados_no_dan_insignia_ni_panico() {
        for t in [
            "",
            "\n\n",
            "# solo titulo\n",
            "**Fase:**\n**Feature activa:**   \n",
            "Fase: qa\nFeature activa: x\n",
            "**Fase** qa\n",
            "| a | b |\n|--|--|\n| 1 | 2 |\n",
            "\u{0}\u{1}binario\u{fffd}",
            "```\n**Fase:** qa\n```\n",
            "**Fase:** <fase>\n**Feature activa:** —\n",
        ] {
            assert_eq!(parse(t), None, "{t:?}");
        }
    }

    #[test]
    fn tolerancias() {
        // BOM, CRLF, viñeta, solo un campo, sin tabla, tabla sin columna Estado, columnas en otro orden, fila corta.
        let s = parse("\u{feff}# t\r\n\r\n- **Fase:** `implementacion`\r\n").unwrap();
        assert_eq!(
            (s.phase.as_deref(), s.feature.as_deref()),
            (Some("implementacion"), None)
        );
        let s = parse("**Feature activa**: pagos\n").unwrap();
        assert_eq!(
            (s.feature.as_deref(), s.phase.as_deref()),
            (Some("pagos"), None)
        );
        let s = parse("**Fase:** prd\n| a | b |\n|---|---|\n| 1 | 2 |\n").unwrap();
        assert_eq!(s.stories, StoryCounts::default());
        let s = parse("**Fase:** prd\n| # | Estado | Story |\n|---|---|---|\n| 1 | pendiente | x |\n| 2 | COMPLETADA | y |\n").unwrap();
        assert_eq!((s.stories.pendiente, s.stories.completada), (1, 1));
        let s = parse("**Fase:** prd\n| # | Story | Estado |\n|---|---|---|\n| 1 |\n").unwrap();
        assert_eq!(s.stories.total(), 0);
    }

    #[test]
    fn feature_larga_se_acorta_y_no_parte_utf8() {
        let s = parse(&format!(
            "**Feature activa:** {}\n**Fase:** qa\n",
            "ñandú ".repeat(30)
        ))
        .unwrap();
        assert!(s.label().ends_with('…'));
        assert!(s.label().chars().count() <= 2 + 3 + FEATURE_MAX);
    }

    #[test]
    fn rutas_que_tocan_el_archivo() {
        let w = Root::Wsl {
            distro: "U".into(),
            path: "/home/a/p".into(),
        };
        assert!(touches_state(&w, &["/home/a/p/PROJECT-STATE.md".into()]));
        assert!(!touches_state(
            &w,
            &[
                "/home/a/p/src/PROJECT-STATE.md".into(),
                "/home/a/p/otro.md".into()
            ]
        ));
        assert!(touches_state(&w, &["/home/a/p".into()]), "`full` degradado");
        let l = Root::Local {
            path: "C:\\dev\\p".into(),
        };
        assert!(touches_state(&l, &["c:\\dev\\p\\PROJECT-STATE.md".into()]));
        assert!(!touches_state(&l, &["C:\\dev\\p\\x\\a.rs".into()]));
    }

    fn tmp() -> tempfile::TempDir {
        tempfile::Builder::new().prefix("dev32").tempdir().unwrap()
    }

    #[test]
    fn lectura_local_ausente_o_raro_es_none() {
        let d = tmp();
        let root = Root::Local {
            path: d.path().to_string_lossy().into(),
        };
        let pool = HelperPool::wsl();
        assert_eq!(read(&root, &pool), None);
        std::fs::write(d.path().join(STATE_FILE), [0xff, 0xfe, 0x00]).unwrap();
        assert_eq!(read(&root, &pool), None);
        std::fs::write(d.path().join(STATE_FILE), "**Fase:** prd\n").unwrap();
        assert_eq!(read(&root, &pool).unwrap().phase.as_deref(), Some("prd"));
    }

    /// Copia del estado real en una carpeta temporal: nunca se escribe en el original.
    #[test]
    fn monitor_local_actualiza_en_menos_de_2_s() {
        let d = tmp();
        let f = d.path().join(STATE_FILE);
        // Fase fijada para no depender de la del repo real.
        let base: String = REAL
            .lines()
            .map(|l| {
                if l.starts_with("**Fase:**") {
                    "**Fase:** implementacion"
                } else {
                    l
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        std::fs::write(&f, &base).unwrap();
        let root = Root::Local {
            path: d.path().to_string_lossy().into(),
        };
        let (tx, rx) = channel();
        let m = AgfMonitor::spawn(&root, HelperPool::wsl(), tx, Arc::new(|| {}));
        let Event::Agf { state: Some(s), .. } = rx.recv_timeout(Duration::from_secs(2)).unwrap()
        else {
            panic!("sin estado inicial")
        };
        assert_eq!(s.phase.as_deref(), Some("implementacion"));
        let touch = m.on_paths();
        // Un evento ajeno no relee.
        touch(&[d.path().join("otro.rs").to_string_lossy().into()]);
        assert!(rx.recv_timeout(Duration::from_millis(600)).is_err());
        let t = Instant::now();
        std::fs::write(
            &f,
            base.replacen("**Fase:** implementacion", "**Fase:** qa", 1),
        )
        .unwrap();
        touch(&[f.to_string_lossy().into()]);
        let Event::Agf { state: Some(s), .. } = rx.recv_timeout(Duration::from_secs(2)).unwrap()
        else {
            panic!()
        };
        assert_eq!(s.phase.as_deref(), Some("qa"));
        let ms = t.elapsed().as_millis();
        println!("agf: relectura y emision en {ms} ms");
        assert!(ms < 1000, "{ms} ms");
        // Borrar el archivo quita la insignia.
        std::fs::remove_file(&f).unwrap();
        touch(&[f.to_string_lossy().into()]);
        assert!(matches!(
            rx.recv_timeout(Duration::from_secs(2)).unwrap(),
            Event::Agf { state: None, .. }
        ));
    }

    #[test]
    fn proyecto_sin_archivo_no_emite_nada() {
        let (tx, rx) = channel();
        let _m = AgfMonitor::spawn_with(
            Root::Local { path: "x".into() },
            Arc::new(|| None),
            tx,
            Arc::new(|| {}),
        );
        assert!(rx.recv_timeout(Duration::from_millis(400)).is_err());
    }
}
