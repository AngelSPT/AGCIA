//! FR-32 / S65 (architecture §9.4): ningún código de producción crea un proceso con `Command::new` salvo el constructor
//! único `agm_git::proc::command` (que añade `CREATE_NO_WINDOW` en Windows). Un `Command::new(` nuevo en `crates/*/src`
//! rompe este test, salvo excepción por línea en `console-allow.txt` (formato: `ruta | texto de la línea | motivo`).
//! Se ignora el código de tests unitarios (desde `#[cfg(test)]` hasta el final del archivo) y `tests/`, `examples/`.
use std::path::{Path, PathBuf};

fn rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            rs_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// Líneas de producción de `src` con `Command::new(` (o `process::Command::new(`) que no son comentarios.
fn offenders(src: &str) -> Vec<String> {
    let mut v = Vec::new();
    for l in src.lines() {
        let t = l.trim();
        if t.starts_with("#[cfg(test)]") {
            break;
        }
        if t.starts_with("//") {
            continue;
        }
        if t.contains("Command::new(") {
            v.push(t.to_string());
        }
    }
    v
}

#[test]
fn offenders_detecta_command_new() {
    assert_eq!(offenders("fn a() {\n    let c = Command::new(\"x\");\n}\n"), vec!["let c = Command::new(\"x\");".to_string()]);
    assert_eq!(offenders("let c = std::process::Command::new(p);").len(), 1);
    assert!(offenders("// Command::new(\"x\")\nlet c = proc::command(\"x\");").is_empty());
    assert!(offenders("fn a() {}\n#[cfg(test)]\nmod t { fn b() { Command::new(\"x\"); } }").is_empty());
}

#[test]
fn todo_spawn_pasa_por_proc_command() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let allow_txt = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/console-allow.txt")).unwrap_or_default();
    let allow: Vec<(String, String)> = allow_txt
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#'))
        .map(|l| {
            let mut it = l.splitn(3, '|').map(str::trim);
            let (f, t, motivo) = (it.next().unwrap_or(""), it.next().unwrap_or(""), it.next().unwrap_or(""));
            assert!(!motivo.is_empty(), "excepción sin motivo en console-allow.txt: {l}");
            (f.to_string(), t.to_string())
        })
        .collect();
    let mut files = Vec::new();
    for c in std::fs::read_dir(crates).unwrap().flatten() {
        let src = c.path().join("src");
        if src.is_dir() {
            rs_files(&src, &mut files);
        }
    }
    assert!(files.len() > 20, "no se encontraron los fuentes de los crates");
    let mut bad = Vec::new();
    for f in files {
        if f.file_name().is_some_and(|n| n == "proc.rs") {
            continue;
        }
        let rel = f.strip_prefix(crates).unwrap().to_string_lossy().replace('\\', "/");
        for line in offenders(&std::fs::read_to_string(&f).unwrap()) {
            if !allow.iter().any(|(af, at)| *af == rel && *at == line) {
                bad.push(format!("{rel}: {line}"));
            }
        }
    }
    assert!(bad.is_empty(), "Command::new fuera de agm_git::proc::command (abre consola en Windows, FR-32):\n{}", bad.join("\n"));
}
