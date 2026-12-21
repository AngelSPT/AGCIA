//! Story 178 (FR-120). Revisión de solo lectura entre el archivo actual y una captura del editor.
use super::{Document, Eol, ReadOnly, EDIT_MAX};
use crate::linediff;
use crate::tree::{HelperPool, Root};
use crate::viewer::MAX_LINE_CHARS;
use ropey::Rope;
use std::fmt::Write;

// La tabla de líneas del diff puede ser enorme incluso con un fichero pequeño lleno de saltos.
const MAX_LINES: usize = 200_000;
const MAX_ROWS: usize = 20_000;
const MAX_KIB: usize = 512;

/// Solo el texto compartido y sus metadatos. Se puede enviar al ejecutor de fondo sin copiar la historia.
pub struct ComparisonSnapshot {
    buffer: Rope,
    final_newline: bool,
    format: String,
    read_only: Option<ReadOnly>,
}

#[derive(Debug)]
pub struct DiskComparison {
    /// Diff unificado para mostrar, con avisos si se acotó la vista.
    pub diff: String,
    /// SHA-256 de los bytes completos leídos. Al sobrescribir usarlo como base de
    /// [super::commit] con overwrite=false. Al recargar cotejarlo con el nuevo documento.
    pub disk_sha256: String,
}

impl Document {
    pub fn comparison_snapshot(&self) -> ComparisonSnapshot {
        let eol = match self.eol {
            Eol::Lf => "LF",
            Eol::CrLf => "CRLF",
            Eol::Cr => "CR",
        };
        let mixed = if self.mixed_eol { " (mixtos)" } else { "" };
        let final_newline = self.writes_final_newline();
        let end = if final_newline { "con" } else { "sin" };
        ComparisonSnapshot {
            buffer: self.buffer.clone(),
            final_newline,
            format: format!(
                "{} · {eol}{mixed} · {end} salto final",
                self.encoding.label()
            ),
            read_only: self.read_only.clone(),
        }
    }
}

impl ComparisonSnapshot {
    fn text(&self) -> Result<String, String> {
        if let Some(reason) = &self.read_only {
            return Err(reason.to_string());
        }
        // Un byte de Windows-1252 puede ocupar hasta tres bytes en el Rope UTF-8.
        if self.buffer.len_bytes() > 3 * EDIT_MAX as usize || self.buffer.len_lines() > MAX_LINES {
            return Err(format!(
                "La comparación admite hasta 15 MiB de texto y {MAX_LINES} líneas por versión"
            ));
        }
        let mut text = self.buffer.to_string();
        if self.final_newline {
            text.push('\n');
        }
        Ok(text)
    }

    /// Bloqueante. Se lee una sola vez con el mismo límite, helper y decodificador que al editar.
    pub fn compare_disk(
        &self,
        root: &Root,
        full: &str,
        pool: &HelperPool,
    ) -> Result<DiskComparison, String> {
        let disk = Document::load(root, full, pool)?;
        let snapshot = disk.comparison_snapshot();
        let base = snapshot.text()?;
        let actual = self.text()?;
        let mut diff = format!(
            "--- Disco · {}\n+++ Editor · {}\n",
            snapshot.format, self.format
        );
        if base == actual {
            diff.push_str("Sin diferencias de texto tras normalizar los finales de línea.\n");
        } else {
            let changes = linediff::timed_diff(&base, &actual, linediff::DEADLINE)
                .ok_or("El cálculo de la comparación tardó demasiado")?;
            append_changes(&mut diff, &changes);
        }
        Ok(DiskComparison {
            diff,
            disk_sha256: disk.base_sha256.ok_or("Falta la versión del disco")?,
        })
    }
}

// Formatear solo lo que se va a mostrar. Ningún recorte afecta al diff ni al hash utilizados.
fn append_changes<'a>(out: &mut String, changes: &similar::TextDiff<'a, 'a, 'a, str>) {
    let mut body = String::new();
    let mut rows = 0;
    let mut partial = false;
    let mut clipped = false;
    // Si se escapa un control, también hay que distinguir las barras literales de ambas versiones.
    // Sin controles se conservan las rutas y el código tal cual.
    let hunks: Vec<_> = changes.unified_diff().iter_hunks().collect();
    let controls = hunks
        .iter()
        .flat_map(|h| h.iter_changes())
        .take(MAX_ROWS)
        .any(|change| {
            change
                .value()
                .trim_end_matches('\n')
                .chars()
                .take(MAX_LINE_CHARS)
                .any(char::is_control)
        });
    'hunks: for hunk in hunks {
        for (i, change) in hunk.iter_changes().enumerate() {
            let start = body.len();
            if i == 0 {
                writeln!(body, "{}", hunk.header()).unwrap();
            }
            write!(body, "{}", change.tag()).unwrap();
            for (i, c) in change.value().trim_end_matches('\n').chars().enumerate() {
                if i == MAX_LINE_CHARS {
                    body.push('…');
                    clipped = true;
                    break;
                }
                if controls && (c.is_control() || c == '\\') {
                    body.extend(c.escape_default());
                } else {
                    body.push(c);
                }
            }
            body.push('\n');
            if change.missing_newline() {
                body.push_str("\\ Sin salto final\n");
            }
            if rows == MAX_ROWS || body.len() > MAX_KIB * 1024 {
                body.truncate(start);
                partial = true;
                break 'hunks;
            }
            rows += 1;
        }
    }
    if partial {
        writeln!(out, "Comparación parcial. La vista admite hasta {MAX_ROWS} líneas de contenido o {MAX_KIB} KiB.").unwrap();
    }
    if clipped {
        writeln!(
            out,
            "Las líneas de más de {MAX_LINE_CHARS} caracteres se muestran recortadas."
        )
        .unwrap();
    }
    if controls {
        out.push_str("Los caracteres de control y las barras invertidas se muestran como secuencias de escape.\n");
    }
    out.push_str(&body);
}
