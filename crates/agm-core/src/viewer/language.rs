//! Resolución común al visor, al editor incremental y a los bloques de código.
//! Solo se consulta la ruta y la primera línea ya leída, incluso para proyectos WSL.
use super::{assets, too_long, SyntaxReference, SyntaxSet};

/// Gramática con la que se colorea el archivo. `None` significa texto plano.
pub fn detect_syntax(
    ss: &'static SyntaxSet,
    path: &str,
    first_line: &str,
) -> Option<&'static SyntaxReference> {
    resolve(ss, path, first_line).map(|(syntax, _)| syntax)
}

pub(super) fn for_file(path: &str, first_line: &str) -> (Option<&'static SyntaxReference>, String) {
    match resolve(&assets().ss, path, first_line) {
        Some((syntax, language)) => (Some(syntax), language.to_owned()),
        None => (None, "Texto".into()),
    }
}

fn resolve<'a>(
    ss: &'a SyntaxSet,
    path: &str,
    first_line: &str,
) -> Option<(&'a SyntaxReference, &'a str)> {
    let name = path.rsplit(['/', '\\']).next()?.to_ascii_lowercase();
    let (stem, ext) = name.rsplit_once('.').unwrap_or((&name, ""));
    let first = if too_long(first_line) {
        ""
    } else {
        first_line.trim_start_matches('\u{feff}').trim_start()
    };

    // Para formatos sin gramática completa en two-face, mostrar el nombre real y usar
    // la gramática compatible con su estructura. Astro mezcla TypeScript y etiquetas.
    let template = match ext {
        "astro" => Some(("Astro", "TypeScriptReact")),
        "mdx" => Some(("MDX", "Markdown")),
        "razor" | "cshtml" => Some(("Razor", "HTML")),
        "php" if stem.ends_with(".blade") => Some(("Blade", "PHP")),
        "hbs" | "handlebars" | "mustache" => Some(("Handlebars", "HTML (Jinja2)")),
        "djhtml" | "django" => Some(("Django", "HTML (Jinja2)")),
        "html" | "htm" if first.starts_with("{% load ") => Some(("Django", "HTML (Jinja2)")),
        "ejs" => Some(("EJS", "HTML")),
        _ => None,
    };
    if let Some((label, grammar)) = template {
        return ss.find_syntax_by_name(grammar).map(|s| (s, label));
    }

    // Los nombres completos (CMakeLists.txt, requirements.txt, nginx.conf, go.mod…)
    // y las extensiones dobles (*.js.erb, *.html.j2…) son más precisos que el sufijo.
    let by_ext = |ext: &str| ss.find_syntax_by_extension(ext);
    let compound = || {
        let dot = stem.rfind('.')?;
        by_ext(&name[dot + 1..])
    };
    let syntax = named_file(&name, first)
        .and_then(|n| ss.find_syntax_by_name(n))
        .or_else(|| by_ext(&name))
        .or_else(compound)
        .or_else(|| extension(ext, stem, first).and_then(|n| ss.find_syntax_by_name(n)))
        .or_else(|| by_ext(ext))
        .or_else(|| from_content(ss, first))?;
    (syntax.name != "Plain Text").then_some((syntax, &syntax.name))
}

const SHELL: &str = "Bourne Again Shell (bash)";
const JS: &str = "JavaScript (Babel)";

fn named_file(name: &str, first_line: &str) -> Option<&'static str> {
    Some(match name {
        "dockerfile" | "containerfile" => "Dockerfile",
        _ if name.starts_with("dockerfile.") || name.starts_with("containerfile.") => "Dockerfile",
        _ if name.starts_with(".env.") => "DotENV",
        ".envrc" | "gradlew" | "mvnw" => SHELL,
        ".dockerignore" | ".ignore" | ".npmignore" | ".eslintignore" | ".prettierignore"
        | ".rgignore" => "Git Ignore",
        ".npmrc" | ".flake8" | ".pypirc" => "INI",
        ".gitconfig.local" => "Git Config",
        ".babelrc" | ".swcrc" | ".hintrc" | ".nycrc" | ".bowerrc" | "composer.lock" => "JSON",
        ".eslintrc" | ".prettierrc" | ".stylelintrc" => {
            if first_line.starts_with(['{', '[']) {
                "JSON"
            } else {
                "YAML"
            }
        }
        "justfile" | ".justfile" => "Makefile",
        "odoo-bin" => "Python",
        "web.config" | "app.config" | "packages.config" | "nuget.config" => "XML",
        "artisan" => "PHP",
        _ if name.starts_with("requirements-") && name.ends_with(".txt") => "Requirements.txt",
        _ => return None,
    })
}

fn extension(ext: &str, stem: &str, first: &str) -> Option<&'static str> {
    Some(match ext {
        "conf" => "INI",
        "ps1xml" | "csproj" | "vbproj" | "fsproj" | "vcxproj" | "targets" | "props" | "nuspec"
        | "xsl" | "wsdl" | "iml" | "axml" | "fxml" | "plist" | "storyboard" | "xib" | "qweb"
        | "xul" => "XML",
        "aidl" => "Java",
        "h" if first.starts_with("#import ") => "Objective-C",
        "h" => "C",
        "fs" if first.starts_with("#version ") => "GLSL",
        "fs" => "F#",
        "containerfile" => "Dockerfile",
        "json5" | "es" | "jscad" => JS,
        "jsonc" | "jsonl" | "ndjson" | "geojson" | "webmanifest" | "code-workspace"
        | "code-snippets" | "har" => "JSON",
        "postcss" | "pcss" | "wxss" => "CSS",
        "psql" | "pgsql" | "mysql" => "SQL",
        "html" | "htm" if first.starts_with("{%") || first.starts_with("{#") => "HTML (Jinja2)",
        "jinja" | "jinja2" if stem.ends_with(".html") || stem.ends_with(".htm") => "HTML (Jinja2)",
        "php8" | "ctp" => "PHP",
        "rake" => "Ruby",
        "ksh" | "bashrc" => SHELL,
        _ => return None,
    })
}

fn from_content<'a>(ss: &'a SyntaxSet, line: &str) -> Option<&'a SyntaxReference> {
    if line.is_empty() {
        return None;
    }
    let grammar = if let Some(cmd) = line.strip_prefix("#!") {
        interpreter(cmd)
    } else if line.starts_with("<odoo>") || line.starts_with("<openerp>") {
        Some("XML")
    } else if line.starts_with('<') {
        // El volcado clasifica HTML genérico como Svelte si no hay extensión.
        let lower = line.to_ascii_lowercase();
        (lower.starts_with("<!doctype html")
            || lower.starts_with("<html>")
            || lower.starts_with("<html "))
        .then_some("HTML")
    } else {
        None
    };
    grammar
        .and_then(|n| ss.find_syntax_by_name(n))
        .or_else(|| ss.find_syntax_by_first_line(line))
}

/// Un shebang no se ejecuta. Se omiten las opciones y asignaciones de `env -S` y
/// se reconoce el intérprete, sin confundir `ts-node` con `node`.
fn interpreter(cmd: &str) -> Option<&'static str> {
    let mut words = cmd.split_ascii_whitespace();
    let mut program = words.next()?.rsplit('/').next()?;
    if program == "env" {
        loop {
            let word = words.next()?;
            if matches!(word, "-u" | "--unset" | "-C" | "--chdir") {
                words.next()?;
            } else if !word.starts_with('-') && !word.contains('=') {
                program = word.rsplit('/').next()?;
                break;
            }
        }
    }
    let base = program.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
    Some(match base {
        "python" | "pypy" => "Python",
        "node" | "nodejs" | "bun" => JS,
        "deno" | "ts-node" | "ts-node-esm" => "TypeScript",
        "tsx" => "TypeScriptReact",
        "pwsh" | "powershell" => "PowerShell",
        "bash" | "dash" | "ash" | "sh" | "zsh" | "ksh" => SHELL,
        "awk" | "gawk" | "mawk" => "AWK",
        "perl" => "Perl",
        "dart" => "Dart",
        "java" => "Java",
        "groovy" => "Groovy",
        "kotlin" => "Kotlin",
        "rust-script" | "cargo" => "Rust",
        "lua" | "luajit" => "Lua",
        "Rscript" => "R",
        "tclsh" => "Tcl",
        "scala" => "Scala",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewer::{Highlighter, IncHighlighter, MAX_LINE_CHARS};
    use std::collections::HashSet;
    use std::time::Duration;

    #[test]
    fn se_reconocen_las_extensiones_de_todo_el_catalogo() {
        let ss = &assets().ss;
        let mut names = HashSet::new();
        let mut formats = HashSet::new();
        for syntax in ss.syntaxes().iter().filter(|s| s.name != "Plain Text") {
            for ext in &syntax.file_extensions {
                // Las gramáticas pueden compartir extensión (.h, .js, .fs…). Contar
                // únicamente la gramática realmente seleccionada para cada formato.
                let path = if ext.starts_with('.') {
                    ext.clone()
                } else {
                    format!("archivo.{ext}")
                };
                let grammar = detect_syntax(ss, &path, "").expect(&path);
                names.insert(&grammar.name);
                formats.insert(ext.to_ascii_lowercase());
            }
        }
        eprintln!(
            "{} extensiones y nombres, {} gramáticas distintas",
            formats.len(),
            names.len()
        );
        assert!(formats.len() > 400 && names.len() > 150);
    }

    #[test]
    fn nombres_completos_y_compuestos_prevalecen_sobre_el_sufijo() {
        for (path, expected) in [
            (r"C:\mi app\CMakeLists.txt", "CMake"),
            ("app/requirements.txt", "Requirements.txt"),
            ("requirements-dev.txt", "Requirements.txt"),
            ("nginx.conf", "nginx"),
            ("/etc/resolv.conf", "resolv"),
            ("odoo.conf", "INI"),
            ("odoo-bin", "Python"),
            ("componentes/niño.html.j2", "HTML (Jinja2)"),
            ("layout.html.jinja2", "HTML (Jinja2)"),
            ("app/views/item.js.erb", "JavaScript (Rails)"),
            ("cfg.pb.txt", "Protocol Buffer (TEXT)"),
            ("Dockerfile.test.js", "Dockerfile"),
            ("dockerfileHelper.ts", "TypeScript"),
            ("src/Containerfile.dev", "Dockerfile"),
            (".env.staging.local", "DotENV"),
            ("app/.dockerignore", "Git Ignore"),
            ("app/.npmrc", "INI"),
            ("gradlew", SHELL),
            ("gradlew.bat", "Batch File"),
            ("build.gradle.kts", "Kotlin"),
            ("IClient.aidl", "Java"),
            ("application.csproj", "XML"),
            ("Program.fs", "F#"),
            ("app.module.pcss", "CSS"),
            ("settings.JSONC", "JSON"),
            ("logs.ndjson", "JSON"),
            ("service.d.mts", "TypeScript"),
            ("main.CTS", "TypeScript"),
            ("tools.mjs", JS),
            ("next.config.cjs", JS),
            ("foo.unknown", "Texto"),
        ] {
            assert_eq!(for_file(path, "").1, expected, "{path}");
        }
    }

    #[test]
    fn el_contenido_completa_la_deteccion_sin_anular_extensiones_conocidas() {
        for (path, first, expected) in [
            (
                "script",
                "\u{feff}#!/usr/bin/env -S ts-node --esm",
                "TypeScript",
            ),
            (
                "run",
                "#! /usr/bin/env -u PATH DEBUG=1 /usr/bin/tsx",
                "TypeScriptReact",
            ),
            ("run", "#!/usr/local/bin/deno run", "TypeScript"),
            ("run", "#!/usr/bin/env bun", JS),
            ("run", "#!/usr/bin/env nodejs", JS),
            ("run", "#!/usr/bin/env pypy3.11", "Python"),
            ("run", "#!/usr/bin/env -S pwsh -File", "PowerShell"),
            ("run", "#!/usr/bin/gawk -f", "AWK"),
            ("run", "#!/usr/bin/env dart", "Dart"),
            ("run", "#!/usr/bin/kotlin", "Kotlin"),
            ("run", "#!/usr/bin/env lua5.4", "Lua"),
            ("run", "#!/usr/bin/env rust-script", "Rust"),
            ("run", "#!/usr/bin/env pwshrc", "Texto"),
            ("script.py", "#!/usr/bin/env tsx", "Python"),
            ("notas.txt", "#!/usr/bin/env bun", "Texto"),
            ("plantilla", "<!DOCTYPE html>", "HTML"),
            ("index.html", "{% load static %}", "Django"),
            ("base.html", "{% extends 'base.html' %}", "HTML (Jinja2)"),
            ("Renderer.fs", "#version 430", "GLSL"),
            ("app.h", "#import <Foundation/Foundation.h>", "Objective-C"),
            ("vista", " <odoo>", "XML"),
            (".prettierrc", "  {", "JSON"),
            (".prettierrc", "semi: false", "YAML"),
        ] {
            assert_eq!(for_file(path, first).1, expected, "{path}: {first}");
        }
        let long = format!("#!/usr/bin/env tsx {}", "í".repeat(MAX_LINE_CHARS));
        assert_eq!(for_file("run", &long).1, "Texto");
        let mut viewer = Highlighter::new("main.ts", "");
        assert!(viewer.line(&long).is_empty());
        assert!(!viewer.line(&"í".repeat(MAX_LINE_CHARS)).is_empty());
    }

    #[test]
    fn el_tema_distingue_claves_parametros_y_marcadores() {
        let s = &agm_theme::active().syntax;
        for (path, line, token, color) in [
            ("settings.jsonc", r#"{"key":"value"}"#, "key", s.keyword),
            ("settings.jsonc", r#"{"key":"value"}"#, "value", s.string),
            (".env.local", "API_KEY=value", "API_KEY", s.keyword),
            ("view.kt", "fun title(name: String) {}", "name", s.constant),
            ("view.kt", "fun title(name: String) {}", "String", s.r#type),
            ("index.php", "<?php echo $name;", "name", s.constant),
            ("guide.mdx", "# Guía", "Guía", s.keyword),
            ("item.hbs", "<b>{{ title }}</b>", "title", s.constant),
            ("item.hbs", "<b>{{ title }}</b>", "{{", s.r#type),
        ] {
            let mut viewer = Highlighter::new(path, line);
            let offset = line.find(token).unwrap();
            let spans = viewer.line(line);
            let (_, actual) = spans.iter().find(|(r, _)| r.contains(&offset)).unwrap();
            assert_eq!(*actual, color, "{path}: {token}");
        }
    }

    #[test]
    fn el_editor_y_el_visor_colorean_codigo_real_de_frameworks() {
        let samples = [
            ("App.vue", "Vue Component", "<script setup lang=\"ts\">const a = ref(1)</script>\n<template><p>{{ a }}</p></template>"),
            ("Card.svelte", "Svelte", "<script lang=\"ts\">const x = 42;</script>\n<p class=\"card\">{x}</p>"),
            ("page.TSX", "TypeScriptReact", "export function Page() { return <Card title=\"Hola\" />; }"),
            ("App.astro", "Astro", "---\nconst name: string = 'mundo'\n---\n<h1 class=\"title\">{name}</h1>"),
            ("guide.mdx", "MDX", "# Guía\nUsa `pnpm`."),
            ("Index.cshtml", "Razor", "<section id=\"user\">@Model.Name</section>"),
            ("home.blade.php", "Blade", "<div class=\"title\">{{ $title }}</div>"),
            ("index.ejs", "EJS", "<h2 id=\"title\"><%= title %></h2>"),
            ("item.hbs", "Handlebars", "<span title=\"hola\">{{ name }}</span>"),
            ("page.djhtml", "Django", "<a href=\"/\">{{ user.name }}</a>"),
            ("app.php", "PHP", "<?php function welcome($name) { return 'Hola ' . $name; }"),
            ("models.py", "Python", "class Partner(models.Model):\n    name = fields.Char(string='Nombre')"),
            ("view.xml", "XML", "<odoo><record id=\"form\" model=\"ir.ui.view\"/></odoo>"),
            ("MainActivity.kt", "Kotlin", "@Composable fun Greeting(name: String) { Text(\"Hola $name\") }"),
            ("build.gradle", "Groovy", "// app\ndef versionName = '1.0'"),
            ("app/build.gradle.kts", "Kotlin", "val versionName: String = \"1.0\""),
            ("main.dart", "Dart", "class App extends StatelessWidget { Widget build(BuildContext ctx) => Text('Hola'); }"),
        ];
        for (path, name, source) in samples {
            let lines: Vec<_> = source.lines().collect();
            let mut viewer = Highlighter::new(path, lines[0]);
            let mut editor = IncHighlighter::new(path, lines[0]);
            assert_eq!(viewer.language, name, "{path}");
            assert_eq!(editor.language, name, "{path}");
            assert!(editor.advance(
                &mut |i| lines.get(i).map(|l| (*l).to_owned()),
                lines.len(),
                Duration::from_secs(5),
            ));
            let mut colors = HashSet::new();
            for (i, line) in lines.iter().enumerate() {
                let spans = viewer.line(line);
                assert_eq!(editor.spans(i), Some(&spans), "{path}:{i}");
                colors.extend(spans.into_iter().map(|(_, color)| color));
            }
            colors.remove(&agm_theme::active().terminal.fg);
            assert!(colors.len() >= 3, "{path}: {colors:06x?}");
        }
    }
}
