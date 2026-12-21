//! Story 178. La comparación usa el mismo diálogo modal y el mismo bloqueo de
//! entrada que el conflicto. Solo la acción posterior de resolución toca el archivo.
use super::*;

/// Una comparación no equivale a aceptar la versión del disco. Incluso si otro
/// programa restaura el contenido original o elimina el archivo, Ctrl+S debe
/// volver a pedir la decisión. «Sobrescribir» queda ligado a los bytes vistos.
pub(super) fn commit(
    root: &Root,
    path: &str,
    pool: &HelperPool,
    prepared: &Prepared,
    base: Option<&str>,
    overwrite: bool,
    reviewed: Option<&str>,
) -> Result<editor::WriteOk, SaveError> {
    let Some(sha) = reviewed else {
        return editor::commit(root, path, pool, prepared, base, overwrite);
    };
    if !overwrite && base != Some(sha) {
        return Err(SaveError::Conflict(
            "La versión comparada requiere confirmación".into(),
        ));
    }
    editor::commit(root, path, pool, prepared, Some(sha), false)
}

impl CodeView {
    pub(super) fn show_conflict(&mut self, changed_again: bool, cx: &mut Context<Self>) {
        let title = if changed_again {
            "El archivo volvió a cambiar desde la comparación"
        } else {
            "El archivo cambió en disco"
        };
        let name = self.name();
        self.open_dialog(
            DialogKind::Conflict,
            title.into(),
            format!(
                "Compara «{name}» antes de decidir. Recargar descarta tus cambios. Sobrescribir sustituye el archivo en disco con tu versión. Todavía no se ha escrito nada."
            ),
            vec![
                Choice::new("Cancelar", Tone::Normal),
                Choice::new("Recargar", Tone::Danger),
                Choice::new("Sobrescribir", Tone::Danger),
                Choice::new("Comparar", Tone::Normal),
            ],
            0,
            0,
            cx,
        );
    }

    pub(super) fn compare_disk(&mut self, conflict: bool, cx: &mut Context<Self>) {
        if self.dialog.is_some()
            || self.busy != Busy::No
            || !(conflict || matches!(self.ext, ExtState::Changed(_)))
        {
            return;
        }
        let Some(st) = &self.edit else { return };
        let snapshot = st.doc.comparison_snapshot();
        let rev = st.doc.revision();
        let (root, path, pool) = (self.root.clone(), self.path.clone(), self.pool.clone());
        let (epoch, gen) = (self.epoch, self.reload_gen);
        self.stop_drag();
        self.find.cancel_pending();
        self.open_dialog(
            DialogKind::Compare { conflict },
            format!("Comparar «{}»", self.name()),
            "Leyendo el archivo en disco…".into(),
            vec![Choice::new("Volver (Esc)", Tone::Normal)],
            0,
            0,
            cx,
        );
        // La identidad del diálogo distingue dos comparaciones consecutivas de
        // la misma revisión aunque se cancele antes de terminar la primera.
        let Some(id) = self.dialog.as_ref().map(|d| d.view.entity_id()) else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    agm_core::diag::catch_task(|| snapshot.compare_disk(&root, &path, &pool))
                        .and_then(|r| r)
                        .map(|comparison| {
                            let lines = diffmarks::DiffRows::parse(&comparison.diff);
                            (comparison.disk_sha256, lines)
                        })
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                let Some(d) = v.dialog.as_ref().filter(|d| d.view.entity_id() == id) else {
                    return;
                };
                let lines = if v.epoch != epoch
                    || v.reload_gen != gen
                    || v.edit.as_ref().is_none_or(|st| st.doc.revision() != rev)
                {
                    Err("El documento cambió. Vuelve a comparar.".into())
                } else {
                    result.map(|(sha, lines)| {
                        v.reviewed_sha = Some(sha);
                        DiffList::new(lines)
                    })
                };
                d.view
                    .update(cx, |dialog, cx| dialog.show_comparison(lines, cx));
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::{commit, Document, EditState, HelperPool, Root, SaveError, SaveOpts};
    use std::fs;

    #[test]
    fn comparar_conserva_seleccion_y_deshacer_y_solo_autoriza_la_version_revisada() {
        let temp = std::env::temp_dir();
        let file = temp.join(format!(
            "agm-comparacion-{}-{}.txt",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let path = file.to_str().unwrap();
        let root = Root::Local {
            path: temp.to_str().unwrap().to_string(),
        };
        let pool = HelperPool::wsl();
        let mut st = EditState::new(Document::from_bytes(b"base", false, 4), path).unwrap();
        st.insert("local ").unwrap();
        st.set_cursor(2, true);
        let before = (st.cursor_set(), st.doc.revision());
        let base = st.doc.base();
        let prepared = st.doc.prepare_save(SaveOpts::default()).unwrap();
        let snapshot = st.doc.comparison_snapshot();
        super::editor::save_local(&file, b"disco", None, true).unwrap();
        let diff = snapshot.compare_disk(&root, path, &pool).unwrap();
        assert!(diff.diff.contains("-disco") && diff.diff.contains("+local base"));
        assert_eq!(fs::read(path).unwrap(), b"disco");
        assert_eq!(before, (st.cursor_set(), st.doc.revision()));
        assert!(st.doc.dirty && st.undo());
        assert_eq!(st.doc.text(), "base");
        assert!(st.redo());
        assert_eq!(st.doc.text(), "local base");

        let save = |overwrite, sha: &str| {
            commit(
                &root,
                path,
                &pool,
                &prepared,
                base.as_deref(),
                overwrite,
                Some(sha),
            )
        };
        // Regreso a la base inicial después de cancelar el diálogo. Ni Ctrl+S ni
        // la decisión referida a «disco» autorizan a reemplazar esta otra versión.
        fs::write(path, "base").unwrap();
        for overwrite in [false, true] {
            assert!(matches!(
                save(overwrite, &diff.disk_sha256),
                Err(SaveError::Conflict(_))
            ));
            assert_eq!(fs::read(path).unwrap(), b"base");
        }
        let current = snapshot.compare_disk(&root, path, &pool).unwrap();
        save(true, &current.disk_sha256).unwrap();
        assert_eq!(fs::read(path).unwrap(), b"local base");
        fs::remove_file(path).unwrap();
    }
}
