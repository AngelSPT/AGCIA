//! Manual de usuario embebido (story 67, FR-49, S112/S128/S129). El texto vive en `docs/manual-usuario.md` y se incrusta en el
//! binario (sin red ni archivos externos); la vista es el visor de código en modo documento de solo lectura
//! (`CodeView::new_static`: resaltado de Markdown y ajuste de línea). Aquí también están los tests de sincronía con el
//! registro único de atajos (`agm_core::shortcuts`) y de los encabezados esperados.

/// Título de la vista (cabecera y pestaña).
pub const TITLE: &str = "Manual de usuario";
/// Nombre con el que se elige la gramática de resaltado.
pub const SYNTAX_NAME: &str = "manual-usuario.md";
/// Texto del manual, incrustado en tiempo de compilación.
pub const TEXT: &str = include_str!("../../../docs/manual-usuario.md");

/// Encabezado de la sección con la guía de atajos y del apartado informativo (no testeado contra el registro).
#[cfg(test)]
const GUIDE: &str = "## Guía de atajos";
#[cfg(test)]
const INFO: &str = "### Atajos de readline y del shell (informativos)";

/// Filas `(tecla, ámbito, descripción)` de las tablas de la guía de atajos (hasta el apartado informativo).
#[cfg(test)]
fn guide_rows(text: &str) -> Vec<(String, String, String)> {
    let start = text.find(GUIDE).expect("falta la sección «Guía de atajos»");
    let body = &text[start + GUIDE.len()..];
    let body = body.split(INFO).next().unwrap_or(body);
    body.lines()
        .filter(|l| l.starts_with("| `"))
        .map(|l| {
            let cells: Vec<&str> = l
                .trim()
                .trim_matches('|')
                .split('|')
                .map(str::trim)
                .collect();
            assert!(
                cells.len() >= 4,
                "fila de la guía con menos de 4 columnas: {l}"
            );
            let keys = cells[0].trim_matches('`').to_string();
            (keys, cells[1].to_string(), cells[2].to_string())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use agm_core::shortcuts::SHORTCUTS;

    /// Encabezados `##` que debe tener el manual (alcance de la story 67 y del orquestador).
    const EXPECTED: &[&str] = &[
        "## Qué es AGCIA",
        "## Proyectos y pestañas",
        "## Terminales y paneles",
        "## Shell o Claude",
        "## Recuperar un terminal",
        "## Barras de desplazamiento",
        "## Árbol de archivos",
        "## Portapapeles y arrastrar archivos a la terminal",
        "## Visor y editor",
        "## Panel de sesiones y permisos",
        "## Uso de IA y trabajo",
        "## Decoración de git",
        "## Persistencia y reenganche",
        "## Solución de problemas",
        "## Guía de atajos",
    ];

    #[test]
    fn el_manual_tiene_todas_las_secciones_en_orden() {
        let mut from = 0;
        for h in EXPECTED {
            let at = TEXT[from..]
                .find(&format!("\n{h}\n"))
                .or_else(|| TEXT[from..].starts_with(&format!("{h}\n")).then_some(0));
            let Some(at) = at else {
                panic!("falta el encabezado «{h}» (o está fuera de orden)")
            };
            from += at + h.len();
        }
        assert!(
            TEXT.contains(INFO),
            "falta el apartado informativo de readline/shell"
        );
    }

    #[test]
    fn el_manual_documenta_ajuste_nvidia_recarga_y_ayuda() {
        // QA 58 S3: ambos atajos del ajuste, la nota del overlay de NVIDIA y el comando de la paleta
        for needle in ["Alt+Z", "Alt+Shift+Z", "NVIDIA", "Ajuste de línea"] {
            assert!(TEXT.contains(needle), "el manual no menciona «{needle}»");
        }
        // FR-50: recarga de archivos cambiados en disco
        for needle in [
            "El archivo cambió en disco",
            "Recargar",
            "Mantener los míos",
            "Borrado en disco · Guardar lo recrea",
        ] {
            assert!(TEXT.contains(needle), "el manual no menciona «{needle}»");
        }
        // menú Ayuda y solución de problemas citada por el orquestador
        for needle in [
            "Ayuda",
            "Manual de usuario",
            "install-helper.sh",
            ".inputrc",
        ] {
            assert!(TEXT.contains(needle), "el manual no menciona «{needle}»");
        }
        // v1.3 (story 75, FR-57): barras (terminal con historial y modo lento) e imágenes (formatos, límites y zoom)
        for needle in [
            "### Barra en las terminales",
            "modo copia",
            "Modo lento",
            agm_core::tmuxscroll::DEGRADED_NOTICE,
            "### Imágenes",
            "100 megapíxeles",
            "50 MB",
            "Ajustar",
        ] {
            assert!(TEXT.contains(needle), "el manual no menciona «{needle}»");
        }
    }

    #[test]
    fn el_manual_documenta_la_multiseleccion_y_los_lotes_de_v1_4() {
        // v1.4 (story 79, FR-64): selección, operaciones en bloque, arrastre, menú y sus límites
        for needle in [
            "**Selección múltiple**",
            "### Operaciones en bloque: límites y avisos",
            "Eliminar N elementos",
            "N elementos",
            "**256**",
            "Explorador de Windows",
            "Cancelar",
            "K de N completados",
            "Papelera",
        ] {
            assert!(TEXT.contains(needle), "el manual no menciona «{needle}»");
        }
    }

    #[test]
    fn el_manual_documenta_los_enlaces_de_ruta_de_v1_5() {
        // v1.5 (story 83, FR-65…70): gesto, formatos, destinos, URLs/OSC 8, wrap y límites
        for needle in [
            "versión 1.5",
            "### Enlaces de ruta en la terminal",
            "Solo se enlaza lo que existe",
            "OSC 8",
            "tmux 3.4",
            "entre comillas",
            "el cursor sigue siendo la mano",
            "modo copia",
            "install-helper.sh",
            "`~/...` tampoco se expande",
            "no se envía a tmux",
        ] {
            assert!(TEXT.contains(needle), "el manual no menciona «{needle}»");
        }
    }

    #[test]
    fn cada_atajo_del_registro_esta_en_la_guia_con_su_tecla_ambito_y_descripcion() {
        let rows = guide_rows(TEXT);
        for s in SHORTCUTS {
            let want = (
                s.keys.to_string(),
                s.scope.label().to_string(),
                s.desc.to_string(),
            );
            assert!(rows.contains(&want), "el atajo `{}` ({}) «{}» del registro no está en la guía del manual (o su ámbito/descripción difieren)", s.keys, s.scope.label(), s.desc);
        }
    }

    #[test]
    fn la_guia_no_lista_atajos_que_no_existan_en_el_registro() {
        let rows = guide_rows(TEXT);
        assert!(rows.len() >= SHORTCUTS.len());
        for (keys, scope, desc) in &rows {
            assert!(
                SHORTCUTS
                    .iter()
                    .any(|s| s.keys == keys && s.scope.label() == scope && s.desc == desc),
                "la guía lista `{keys}` ({scope}) «{desc}», que no está en agm_core::shortcuts"
            );
        }
        // sin filas duplicadas
        let mut seen = std::collections::HashSet::new();
        for (k, sc, _) in &rows {
            assert!(
                seen.insert((k.clone(), sc.clone())),
                "fila repetida en la guía: `{k}` ({sc})"
            );
        }
    }

    #[test]
    fn toda_tecla_de_la_guia_tiene_una_explicacion() {
        let start = TEXT.find(GUIDE).unwrap();
        for l in TEXT[start..]
            .split(INFO)
            .next()
            .unwrap()
            .lines()
            .filter(|l| l.starts_with("| `"))
        {
            let cells: Vec<&str> = l
                .trim()
                .trim_matches('|')
                .split('|')
                .map(str::trim)
                .collect();
            assert!(
                cells[3].chars().count() >= 20,
                "explicación demasiado corta (o vacía) en: {l}"
            );
        }
    }

    #[test]
    fn el_manual_es_un_markdown_razonable() {
        assert!(TEXT.starts_with("# Manual de usuario de AGCIA"));
        assert!(
            TEXT.len() > 8_000 && TEXT.len() < 400_000,
            "tamaño inesperado: {}",
            TEXT.len()
        );
        // sin enlaces web (S128: texto plano, sin red)
        assert!(!TEXT.contains("http://") && !TEXT.contains("https://"));
    }
}
