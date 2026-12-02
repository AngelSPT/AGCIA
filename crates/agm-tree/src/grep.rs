//! Story 135 (FR-96, S311): motor de búsqueda global de texto bajo una carpeta. Dos motores con el mismo resultado:
//! `rg --json` si hay un `rg` utilizable (se invoca por vector de argumentos, jamás por shell) y, si no, un recorrido propio con
//! `ignore::WalkBuilder` + `regex`. Ambos respetan `.gitignore`, excluyen `.git`/`node_modules`/`target` y los archivos ocultos,
//! aplican globs de inclusión/exclusión, entregan los resultados en lotes (streaming), se detienen con la bandera de
//! cancelación, y acotan el tiempo y el número de resultados (`truncated`). Sin gpui ni E/S de red.
use agm_proto::{SearchHit, SEARCH_MAX_LINE};
use regex::{Regex, RegexBuilder};
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, RecvTimeoutError};
use std::time::{Duration, Instant};

/// Carpetas que nunca se recorren (además de `.git` y lo ignorado por `.gitignore`).
pub const DEFAULT_EXCLUDED_DIRS: [&str; 2] = ["node_modules", "target"];
/// Archivos de más de este tamaño se omiten en el recorrido propio.
const MAX_FILE_BYTES: u64 = 5 * 1024 * 1024;
/// Un lote se envía al llegar a estas coincidencias o bytes de texto.
const BATCH_HITS: usize = 200;
const BATCH_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone)]
pub struct GrepOpts {
    pub root: PathBuf,
    pub pattern: String,
    /// `true` = expresión regular; `false` = texto literal.
    pub regex: bool,
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub include: Vec<String>,
    pub exclude: Vec<String>,
    /// Tope de coincidencias; la siguiente marca `truncated`.
    pub max_results: usize,
    pub timeout: Duration,
    /// Binario `rg` a usar; `None` = recorrido propio.
    pub rg: Option<PathBuf>,
}

impl GrepOpts {
    pub fn new(root: impl Into<PathBuf>, pattern: impl Into<String>) -> Self {
        GrepOpts {
            root: root.into(),
            pattern: pattern.into(),
            regex: false,
            case_sensitive: false,
            whole_word: false,
            include: vec![],
            exclude: vec![],
            max_results: agm_proto::SEARCH_MAX_RESULTS,
            timeout: Duration::from_millis(agm_proto::SEARCH_TIMEOUT_MS),
            rg: None,
        }
    }
}

/// Cómo terminó la búsqueda.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GrepEnd {
    /// Tope de resultados o de tiempo alcanzado.
    pub truncated: bool,
    pub cancelled: bool,
    /// `"rg"` o `"walk"`.
    pub engine: &'static str,
}

/// Compila el patrón del usuario (literal escapado o regex; palabra completa y mayúsculas según `o`).
pub fn compile(o: &GrepOpts) -> Result<Regex, String> {
    if o.pattern.is_empty() {
        return Err("patrón vacío".into());
    }
    let base = if o.regex {
        o.pattern.clone()
    } else {
        regex::escape(&o.pattern)
    };
    let src = if o.whole_word {
        format!(r"\b(?:{base})\b")
    } else {
        base
    };
    RegexBuilder::new(&src)
        .case_insensitive(!o.case_sensitive)
        .size_limit(10 << 20)
        .build()
        .map_err(|e| e.to_string())
}

struct Batcher<'a> {
    buf: Vec<SearchHit>,
    bytes: usize,
    count: usize,
    max: usize,
    sink: &'a mut dyn FnMut(Vec<SearchHit>),
}

impl Batcher<'_> {
    /// `false` = tope alcanzado: esta coincidencia NO se entrega (y hay que marcar `truncated`).
    fn push(&mut self, h: SearchHit) -> bool {
        if self.count >= self.max {
            return false;
        }
        self.count += 1;
        self.bytes += h.text.len() + h.path.len() + 32;
        self.buf.push(h);
        if self.buf.len() >= BATCH_HITS || self.bytes >= BATCH_BYTES {
            self.flush();
        }
        true
    }
    fn flush(&mut self) {
        if !self.buf.is_empty() {
            self.bytes = 0;
            (self.sink)(std::mem::take(&mut self.buf));
        }
    }
}

/// Ejecuta la búsqueda y entrega los lotes a `sink` (en orden de hallazgo). Con `rg` y fallo al lanzarlo (o `rg` que falla sin
/// resultados) cae al recorrido propio. `Err` = patrón inválido o raíz inexistente.
pub fn run(
    o: &GrepOpts,
    cancel: &AtomicBool,
    sink: &mut dyn FnMut(Vec<SearchHit>),
) -> Result<GrepEnd, String> {
    let re = compile(o)?;
    if !o.root.is_dir() {
        return Err(format!("no es una carpeta: {}", o.root.display()));
    }
    let mut b = Batcher {
        buf: vec![],
        bytes: 0,
        count: 0,
        max: o.max_results.max(1),
        sink,
    };
    let deadline = Instant::now() + o.timeout;
    if let Some(bin) = &o.rg {
        if let Some(end) = run_rg(bin, o, cancel, deadline, &mut b) {
            b.flush();
            return Ok(end);
        }
    }
    let end = run_walk(&re, o, cancel, deadline, &mut b);
    b.flush();
    Ok(end)
}

fn rel(root: &Path, p: &Path) -> String {
    let r = p.strip_prefix(root).unwrap_or(p);
    r.components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

/// Entrega las coincidencias de una línea (sin salto); `ranges` son rangos en bytes. `false` = tope alcanzado.
fn push_line_hits(
    b: &mut Batcher,
    path: &str,
    line_no: u32,
    line: &str,
    ranges: impl Iterator<Item = (usize, usize)>,
) -> bool {
    let mut text: Option<String> = None;
    for (s, e) in ranges {
        if e <= s {
            continue;
        }
        let Some(pre) = line.get(..s) else { continue };
        let col = pre.chars().count();
        if col >= SEARCH_MAX_LINE {
            break;
        }
        let len = line.get(s..e).map_or(0, |m| m.chars().count());
        let t = text
            .get_or_insert_with(|| line.chars().take(SEARCH_MAX_LINE).collect())
            .clone();
        let ok = b.push(SearchHit {
            path: path.to_string(),
            line: line_no,
            col: col as u32,
            len: len as u32,
            text: t,
        });
        if !ok {
            return false;
        }
    }
    true
}

fn overrides(o: &GrepOpts) -> Option<ignore::overrides::Override> {
    let mut ob = ignore::overrides::OverrideBuilder::new(&o.root);
    for g in &o.include {
        ob.add(g).ok()?;
    }
    for g in &o.exclude {
        ob.add(&format!("!{g}")).ok()?;
    }
    ob.build().ok()
}

fn run_walk(
    re: &Regex,
    o: &GrepOpts,
    cancel: &AtomicBool,
    deadline: Instant,
    b: &mut Batcher,
) -> GrepEnd {
    let mut end = GrepEnd {
        truncated: false,
        cancelled: false,
        engine: "walk",
    };
    let mut wb = ignore::WalkBuilder::new(&o.root);
    wb.hidden(true)
        .git_ignore(true)
        .git_exclude(true)
        .git_global(false)
        .require_git(false)
        .sort_by_file_name(|a, b| a.cmp(b))
        .filter_entry(|e| {
            e.depth() == 0
                || !(e.file_name() == ".git"
                    || (e.file_type().is_some_and(|t| t.is_dir())
                        && DEFAULT_EXCLUDED_DIRS.iter().any(|d| e.file_name() == *d)))
        });
    if !o.include.is_empty() || !o.exclude.is_empty() {
        match overrides(o) {
            Some(ov) => {
                wb.overrides(ov);
            }
            None => return end, // glob inválido: sin resultados
        }
    }
    for r in wb.build() {
        if cancel.load(Ordering::Relaxed) {
            end.cancelled = true;
            return end;
        }
        if Instant::now() >= deadline {
            end.truncated = true;
            return end;
        }
        let Ok(e) = r else { continue };
        if !e.file_type().is_some_and(|t| t.is_file()) {
            continue;
        }
        if e.metadata().map_or(true, |m| m.len() > MAX_FILE_BYTES) {
            continue;
        }
        let Ok(bytes) = std::fs::read(e.path()) else {
            continue;
        };
        if bytes[..bytes.len().min(8192)].contains(&0) {
            continue; // binario
        }
        let text = String::from_utf8_lossy(&bytes);
        let path = rel(&o.root, e.path());
        for (i, line) in text.split('\n').enumerate() {
            let line = line.strip_suffix('\r').unwrap_or(line);
            if i % 512 == 0 && (cancel.load(Ordering::Relaxed) || Instant::now() >= deadline) {
                end.cancelled = cancel.load(Ordering::Relaxed);
                end.truncated = !end.cancelled;
                return end;
            }
            if !push_line_hits(
                b,
                &path,
                (i + 1) as u32,
                line,
                re.find_iter(line).map(|m| (m.start(), m.end())),
            ) {
                end.truncated = true;
                return end;
            }
        }
    }
    end
}

/// `None` = no se pudo usar `rg` (no arranca, o falla sin dar resultados): quien llama cae al recorrido propio.
fn run_rg(
    bin: &Path,
    o: &GrepOpts,
    cancel: &AtomicBool,
    deadline: Instant,
    b: &mut Batcher,
) -> Option<GrepEnd> {
    let mut cmd = Command::new(bin);
    cmd.args(["--json", "--no-config", "--no-messages", "--no-require-git"]);
    if !o.regex {
        cmd.arg("-F");
    }
    cmd.arg(if o.case_sensitive { "-s" } else { "-i" });
    if o.whole_word {
        cmd.arg("-w");
    }
    for d in DEFAULT_EXCLUDED_DIRS {
        cmd.arg("-g").arg(format!("!{d}"));
    }
    for g in &o.include {
        cmd.arg("-g").arg(g);
    }
    for g in &o.exclude {
        cmd.arg("-g").arg(format!("!{g}"));
    }
    cmd.arg("-e").arg(&o.pattern).arg("--").arg(".");
    cmd.current_dir(&o.root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = cmd.spawn().ok()?;
    let stdout = child.stdout.take()?;
    let (tx, rx) = sync_channel::<Vec<u8>>(1024);
    std::thread::spawn(move || {
        let mut r = std::io::BufReader::new(stdout);
        loop {
            let mut buf = Vec::new();
            match r.read_until(b'\n', &mut buf) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    if tx.send(buf).is_err() {
                        break;
                    }
                }
            }
        }
    });
    let mut end = GrepEnd {
        truncated: false,
        cancelled: false,
        engine: "rg",
    };
    let mut stopped = false;
    loop {
        match rx.recv_timeout(Duration::from_millis(25)) {
            Ok(line) => {
                if !handle_rg_line(&line, b) {
                    end.truncated = true;
                    stopped = true;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        if !stopped && cancel.load(Ordering::Relaxed) {
            end.cancelled = true;
            stopped = true;
        }
        if !stopped && Instant::now() >= deadline {
            end.truncated = true;
            stopped = true;
        }
        if stopped {
            let _ = child.kill();
            let _ = child.wait();
            return Some(end);
        }
    }
    let status = child.wait().ok()?;
    // Código 2 = error de rg; sin resultados lo tratamos como «rg inutilizable» (p. ej. una opción que no soporta).
    if status.code() == Some(2) && b.count == 0 {
        return None;
    }
    Some(end)
}

/// Procesa una línea de `rg --json`; `false` = tope de resultados alcanzado.
fn handle_rg_line(line: &[u8], b: &mut Batcher) -> bool {
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(line) else {
        return true;
    };
    if v["type"] != "match" {
        return true;
    }
    let d = &v["data"];
    let (Some(path), Some(n), Some(text)) = (
        d["path"]["text"].as_str(),
        d["line_number"].as_u64(),
        d["lines"]["text"].as_str(),
    ) else {
        return true;
    };
    let path = path.strip_prefix("./").unwrap_or(path);
    let text = text.strip_suffix('\n').unwrap_or(text);
    let text = text.strip_suffix('\r').unwrap_or(text);
    let ranges: Vec<(usize, usize)> = d["submatches"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|m| Some((m["start"].as_u64()? as usize, m["end"].as_u64()? as usize)))
                .collect()
        })
        .unwrap_or_default();
    push_line_hits(b, path, n as u32, text, ranges.into_iter())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn repo() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        fs::create_dir_all(p.join("src")).unwrap();
        fs::create_dir_all(p.join("node_modules/x")).unwrap();
        fs::create_dir_all(p.join("target/debug")).unwrap();
        fs::write(p.join(".gitignore"), "ignorado.txt\n").unwrap();
        fs::write(
            p.join("src/a.rs"),
            "fn main() {}\nlet Needle = 1; // needle\r\n",
        )
        .unwrap();
        fs::write(p.join("src/b.md"), "áé needle final\nNEEDLEs\n").unwrap();
        fs::write(p.join("ignorado.txt"), "needle\n").unwrap();
        fs::write(p.join(".oculto"), "needle\n").unwrap();
        fs::write(p.join("node_modules/x/i.js"), "needle\n").unwrap();
        fs::write(p.join("target/debug/t.rs"), "needle\n").unwrap();
        fs::write(p.join("bin.dat"), b"needle\0\x01").unwrap();
        d
    }

    fn go(o: &GrepOpts) -> (Vec<SearchHit>, GrepEnd) {
        let mut v = vec![];
        let end = run(o, &AtomicBool::new(false), &mut |h| v.extend(h)).unwrap();
        v.sort_by(|a, b| (&a.path, a.line, a.col).cmp(&(&b.path, b.line, b.col)));
        (v, end)
    }
    fn key(h: &[SearchHit]) -> Vec<(String, u32, u32, u32)> {
        h.iter()
            .map(|h| (h.path.clone(), h.line, h.col, h.len))
            .collect()
    }

    #[test]
    fn walk_coincidencias_y_exclusiones_por_defecto() {
        let d = repo();
        let (h, end) = go(&GrepOpts::new(d.path(), "needle"));
        assert_eq!(end.engine, "walk");
        assert!(!end.truncated && !end.cancelled);
        assert_eq!(
            key(&h),
            [
                ("src/a.rs".into(), 2, 4, 6),
                ("src/a.rs".into(), 2, 19, 6),
                ("src/b.md".into(), 1, 3, 6),
                ("src/b.md".into(), 2, 0, 6),
            ]
        );
        assert_eq!(h[0].text, "let Needle = 1; // needle"); // sin \r
                                                            // Con distinción de mayúsculas.
        let mut o = GrepOpts::new(d.path(), "needle");
        o.case_sensitive = true;
        assert_eq!(go(&o).0.len(), 2);
        // Palabra completa: `NEEDLEs` no cuenta.
        let mut o = GrepOpts::new(d.path(), "needle");
        o.whole_word = true;
        assert_eq!(go(&o).0.len(), 3);
    }

    #[test]
    fn walk_literal_regex_y_patron_invalido() {
        let d = repo();
        let mut o = GrepOpts::new(d.path(), "fn m.in");
        assert!(go(&o).0.is_empty(), "literal: el punto no es comodín");
        o.regex = true;
        assert_eq!(go(&o).0.len(), 1);
        o.pattern = "(".into();
        assert!(run(&o, &AtomicBool::new(false), &mut |_| {}).is_err());
        o.pattern = String::new();
        assert!(run(&o, &AtomicBool::new(false), &mut |_| {}).is_err());
    }

    #[test]
    fn walk_filtros_incluir_excluir() {
        let d = repo();
        let mut o = GrepOpts::new(d.path(), "needle");
        o.include = vec!["*.rs".into()];
        assert!(go(&o).0.iter().all(|h| h.path == "src/a.rs"));
        let mut o = GrepOpts::new(d.path(), "needle");
        o.exclude = vec!["*.md".into()];
        let (h, _) = go(&o);
        assert_eq!(h.len(), 2);
        assert!(h.iter().all(|h| h.path == "src/a.rs"));
    }

    #[test]
    fn walk_tope_cancelacion_y_streaming() {
        let d = tempfile::tempdir().unwrap();
        let body = "x\n".repeat(1000);
        for i in 0..3 {
            fs::write(d.path().join(format!("f{i}.txt")), &body).unwrap();
        }
        let mut o = GrepOpts::new(d.path(), "x");
        o.max_results = 2500;
        let mut lotes = 0;
        let mut n = 0;
        let end = run(&o, &AtomicBool::new(false), &mut |h| {
            lotes += 1;
            n += h.len();
        })
        .unwrap();
        assert_eq!(n, 2500);
        assert!(end.truncated, "hay más que el tope");
        assert!(lotes > 1, "se entrega en lotes");
        // Exactamente el tope y sin más: no trunca.
        o.max_results = 3000;
        assert!(!go(&o).1.truncated);
        // Cancelación previa: termina cancelado y sin resultados.
        let c = AtomicBool::new(true);
        let mut n = 0;
        let end = run(&o, &c, &mut |h| n += h.len()).unwrap();
        assert!(end.cancelled && !end.truncated && n == 0);
        // Tiempo agotado: truncado.
        o.timeout = Duration::ZERO;
        assert!(go(&o).1.truncated);
    }

    #[test]
    fn walk_recorta_lineas_largas() {
        let d = tempfile::tempdir().unwrap();
        let l = format!("{}needle{}\nneedle", "é".repeat(1500), "z".repeat(10));
        fs::write(d.path().join("m.js"), l).unwrap();
        let (h, _) = go(&GrepOpts::new(d.path(), "needle"));
        assert_eq!(h.len(), 1, "la coincidencia tras el recorte no se informa");
        assert_eq!((h[0].line, h[0].col), (2, 0));
    }

    /// `rg` simulado (script): imprime el JSON de `rg --json`; verifica el análisis, el vector de args y la caída al recorrido propio.
    #[test]
    #[cfg(unix)]
    fn rg_json_simulado_y_cae_al_recorrido_propio() {
        use std::os::unix::fs::PermissionsExt;
        let d = repo();
        let sc = tempfile::tempdir().unwrap();
        let bin = sc.path().join("rg-falso");
        let json = r#"{"type":"begin","data":{"path":{"text":"./src/a.rs"}}}
{"type":"match","data":{"path":{"text":"./src/a.rs"},"lines":{"text":"let Needle = 1; // needle\r\n"},"line_number":2,"submatches":[{"match":{"text":"Needle"},"start":4,"end":10},{"match":{"text":"needle"},"start":19,"end":25}]}}
{"type":"match","data":{"path":{"text":"./src/b.md"},"lines":{"text":"áé needle final\n"},"line_number":1,"submatches":[{"match":{"text":"needle"},"start":5,"end":11}]}}
{"type":"summary","data":{}}
"#;
        let args_file = sc.path().join("args.txt");
        fs::write(
            &bin,
            format!(
                "#!/bin/sh\necho \"$@\" > {}\ncat <<'EOF'\n{json}EOF\n",
                args_file.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
        let mut o = GrepOpts::new(d.path(), "needle");
        o.rg = Some(bin.clone());
        o.include = vec!["*.rs".into()];
        o.exclude = vec!["x/**".into()];
        let (h, end) = go(&o);
        assert_eq!(end.engine, "rg");
        assert_eq!(
            key(&h),
            [
                ("src/a.rs".into(), 2, 4, 6),
                ("src/a.rs".into(), 2, 19, 6),
                ("src/b.md".into(), 1, 3, 6),
            ]
        );
        let args = fs::read_to_string(&args_file).unwrap();
        assert!(
            args.contains("--json") && args.contains("-F") && args.contains("-i"),
            "{args}"
        );
        assert!(
            args.contains("-g !node_modules -g !target -g *.rs -g !x/**"),
            "{args}"
        );
        assert!(args.trim_end().ends_with("-e needle -- ."), "{args}");
        // Tope y truncado con rg.
        o.max_results = 2;
        let (h, end) = go(&o);
        assert_eq!((h.len(), end.truncated, end.engine), (2, true, "rg"));
        // rg inexistente: recorrido propio.
        o.max_results = 5000;
        o.rg = Some(sc.path().join("no-existe"));
        assert_eq!(go(&o).1.engine, "walk");
        // rg que falla (código 2) sin resultados: recorrido propio.
        fs::write(&bin, "#!/bin/sh\nexit 2\n").unwrap();
        o.rg = Some(bin);
        o.include.clear();
        o.exclude.clear();
        let (h, end) = go(&o);
        assert_eq!((end.engine, h.len()), ("walk", 4));
    }

    #[test]
    #[cfg(unix)]
    fn rg_cancelacion_mata_el_proceso() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let sc = tempfile::tempdir().unwrap();
        let bin = sc.path().join("rg-lento");
        fs::write(&bin, "#!/bin/sh\nsleep 30\n").unwrap();
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
        let mut o = GrepOpts::new(d.path(), "x");
        o.rg = Some(bin);
        let c = std::sync::Arc::new(AtomicBool::new(false));
        let c2 = c.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            c2.store(true, Ordering::Relaxed);
        });
        let end = run(&o, &c, &mut |_| {}).unwrap();
        assert!(end.cancelled && end.engine == "rg");
    }
}
