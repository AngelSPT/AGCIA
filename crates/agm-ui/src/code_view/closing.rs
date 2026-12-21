//! FR-116. El cierre viaja con el diálogo o la escritura en curso. Al cancelarlos no
//! queda una continuación global que pueda ejecutarse con el siguiente Ctrl+S.
use super::*;
use agm_core::editor::WriteOk;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CloseTarget {
    Tab(String),
    Detach(String),
    Window,
}

impl CloseTarget {
    pub fn includes(&self, session: &str) -> bool {
        match self {
            Self::Tab(s) | Self::Detach(s) => s == session,
            Self::Window => true,
        }
    }
}

/// El dueño del watch es único por ranura, incluso al reabrir la misma ruta.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PendingFile {
    pub session: String,
    path: String,
    owner: u64,
    revision: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Mode {
    Ask,
    Review,
    SaveAll,
}

#[derive(Clone, Eq, PartialEq)]
pub struct ClosePlan {
    pub target: CloseTarget,
    pub files: Vec<PendingFile>,
    // Los descartes se hacen efectivos solo al cerrar. Cancelar conserva también
    // sus buffers y deshacer. Cada WriteOk válido quita una entrada de files.
    skipped: usize,
    mode: Mode,
}

impl std::fmt::Debug for ClosePlan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClosePlan")
            .field("target", &self.target)
            .field("mode", &self.mode)
            .field("pending", &(self.files.len() - self.skipped))
            .finish()
    }
}

impl ClosePlan {
    pub fn new(target: CloseTarget, files: Vec<PendingFile>) -> Self {
        let mode = if files.len() > 1 {
            Mode::Ask
        } else {
            Mode::Review
        };
        Self {
            target,
            files,
            skipped: 0,
            mode,
        }
    }

    pub fn current(&self) -> Option<&PendingFile> {
        self.files.get(self.skipped)
    }

    pub(super) fn choose(mut self, button: usize) -> Option<Self> {
        self.mode = match button {
            1 => Mode::Review,
            2 => Mode::SaveAll,
            _ => return None,
        };
        Some(self)
    }

    pub(super) fn discard(mut self) -> Self {
        self.skipped += 1;
        self
    }
}

/// La conversión aceptada por el usuario modifica la revisión. Solo autoriza ese
/// cambio de codificación, nunca una edición realizada con el diálogo abierto.
pub(super) fn convert_utf8(doc: &mut Document, next: &mut Option<Next>) -> Result<(), SaveError> {
    let before = doc.revision();
    doc.set_encoding(Encoding::Utf8)?;
    if let Some(Next::Batch(plan)) = next {
        let file = &mut plan.files[plan.skipped];
        if file.revision == before {
            file.revision = doc.revision();
        }
    }
    Ok(())
}

/// Solo el WriteOk de esta revisión permite pasar al siguiente documento.
/// Ante conflicto, «Sobrescribir» afecta solo a este archivo y no reanuda el lote.
pub(super) fn finish_write(
    doc: &mut Document,
    prepared: &Prepared,
    result: Result<WriteOk, SaveError>,
    next: &mut Option<Next>,
) -> Result<WriteOk, SaveError> {
    let result = result.and_then(|ok| {
        doc.mark_saved(prepared, &ok)?;
        Ok(ok)
    });
    if let Some(Next::Batch(plan)) = next {
        if result.is_ok() && !doc.dirty {
            plan.files.remove(plan.skipped);
        } else {
            *next = None;
        }
    }
    result
}

impl CodeView {
    /// Captura las modificaciones en orden de la barra, incluidas las aparcadas.
    /// Si ya hay una decisión o escritura en curso, no iniciar otro cierre.
    pub fn pending_files(&self, session: &str, out: &mut Vec<PendingFile>) -> Option<()> {
        if self.has_dialog()
            || self.busy == Busy::Saving
            || (self.is_dirty() && self.busy != Busy::No)
        {
            return None;
        }
        if !self.has_unsaved() {
            return Some(());
        }
        let start = out.len();
        for file in self.files.tabs() {
            let slot = if file.path == self.path {
                self
            } else if let Some(filebar::Parked::Warm(view)) = self.parked.get(&file.path) {
                view
            } else {
                continue;
            };
            if let Some(st) = slot.edit.as_ref().filter(|st| st.doc.dirty) {
                out.push(PendingFile {
                    session: session.to_owned(),
                    path: file.path.clone(),
                    owner: slot.owner,
                    revision: st.doc.revision(),
                });
            }
        }
        // Una ranura sucia sin entrada en la barra nunca autoriza un cierre.
        let dirty =
            usize::from(self.is_dirty()) + self.parked.values().filter(|p| p.is_dirty()).count();
        (out.len() - start == dirty).then_some(())
    }

    pub(super) fn current_matches(&self, plan: &ClosePlan) -> bool {
        plan.current().is_some_and(|file| {
            self.path == file.path
                && self.owner == file.owner
                && self
                    .edit
                    .as_ref()
                    .is_some_and(|st| st.doc.dirty && st.doc.revision() == file.revision)
        })
    }

    /// Un solo paso. El espacio de trabajo vuelve a validar el ámbito completo
    /// después de elegir el modo, guardar o descartar cada archivo.
    pub fn close_step(&mut self, plan: ClosePlan, cx: &mut Context<Self>) {
        if plan.mode == Mode::Ask {
            let scope = match &plan.target {
                CloseTarget::Window => "cerrar la ventana",
                CloseTarget::Tab(_) => "cerrar el proyecto",
                CloseTarget::Detach(_) => "desacoplar el proyecto",
            };
            let count = plan.files.len();
            return self.open_dialog(
                DialogKind::Multiple(plan),
                format!("{count} archivos con cambios sin guardar"),
                format!(
                    "Antes de {scope}, puedes guardar todos los archivos o revisarlos uno por uno."
                ),
                vec![
                    Choice::new("Cancelar", Tone::Normal),
                    Choice::new("Revisar", Tone::Normal),
                    Choice::new("Guardar todos", Tone::Normal),
                ],
                2,
                0,
                cx,
            );
        }
        let Some(i) = plan
            .current()
            .and_then(|file| self.files.index_of(&file.path))
        else {
            return;
        };
        if !self.activate_slot(i, cx) || !self.current_matches(&plan) {
            return;
        }
        if plan.mode == Mode::SaveAll {
            self.save(SaveOpts::default(), Some(Next::Batch(plan)), cx);
        } else {
            self.guard(Next::Batch(plan), cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{convert_utf8, finish_write, ClosePlan, CloseTarget, Mode, Next, PendingFile};
    use agm_core::editor::{self, Document, Encoding, Prepared, SaveError, SaveOpts, WriteOk};

    fn plan(target: CloseTarget) -> ClosePlan {
        let files = [("A", "A1"), ("A", "A2"), ("B", "B1")]
            .into_iter()
            .enumerate()
            .filter(|(_, (s, _))| target.includes(s))
            .map(|(i, (s, path))| PendingFile {
                session: s.into(),
                path: path.into(),
                owner: i as u64,
                revision: 1,
            })
            .collect();
        ClosePlan::new(target, files)
    }

    fn edited() -> Document {
        let mut doc = Document::from_bytes(b"original", false, 8);
        doc.insert(0, "*").unwrap();
        doc
    }

    fn write_ok(p: &Prepared) -> WriteOk {
        let size = p.bytes.len() as u64;
        WriteOk {
            size,
            sha256: Document::from_bytes(&p.bytes, false, size).base().unwrap(),
        }
    }

    fn saved(plan: ClosePlan, doc: &mut Document) -> ClosePlan {
        let mut next = Some(Next::Batch(plan));
        let p = doc.prepare_save(SaveOpts::default()).unwrap();
        finish_write(doc, &p, Ok(write_ok(&p)), &mut next).unwrap();
        let Some(Next::Batch(plan)) = next else {
            panic!("continuación perdida")
        };
        plan
    }

    #[test]
    fn guardar_todos_en_orden_solo_en_el_ambito_elegido() {
        for target in [
            CloseTarget::Window,
            CloseTarget::Tab("A".into()),
            CloseTarget::Detach("A".into()),
        ] {
            let window = target == CloseTarget::Window;
            let start = plan(target);
            assert_eq!(start.mode, Mode::Ask);
            assert!(start.clone().choose(0).is_none());
            let mut step = start.choose(2).unwrap();
            let mut paths = Vec::new();
            while let Some(file) = step.current() {
                assert_eq!(step.mode, Mode::SaveAll);
                paths.push(file.path.clone());
                step = saved(step, &mut edited());
            }
            assert_eq!(
                paths,
                if window {
                    vec!["A1", "A2", "B1"]
                } else {
                    vec!["A1", "A2"]
                }
            );
            assert!(step.files.is_empty());
        }
        assert_eq!(plan(CloseTarget::Detach("B".into())).mode, Mode::Review);
    }

    #[test]
    fn revisar_guardar_a1_y_cancelar_en_a2_conserva_los_editores() {
        let mut docs = [edited(), edited(), edited()];
        let start = plan(CloseTarget::Window).choose(1).unwrap();
        let review = saved(start, &mut docs[0]);
        assert_eq!(review.mode, Mode::Review);
        assert_eq!(review.current().unwrap().path, "A2");
        assert_eq!(review.files, plan(CloseTarget::Window).files[1..]);
        drop(review); // Cancelar no genera otra continuación ni consume los buffers.
        assert!(!docs[0].dirty && docs[0].can_undo());
        for doc in &mut docs[1..] {
            assert!(doc.dirty);
            doc.insert(0, "+").unwrap();
            assert_eq!(doc.text(), "+*original");
        }
    }

    #[test]
    fn descartes_quedan_pendientes_hasta_el_cierre_efectivo() {
        let all = plan(CloseTarget::Window);
        let a1 = all.files[0].clone();
        let review = all.choose(1).unwrap().discard();
        assert_eq!(review.current().unwrap().path, "A2");
        let review = saved(review, &mut edited());
        assert_eq!(review.current().unwrap().path, "B1");
        let done = review.discard();
        assert!(done.current().is_none());
        assert_eq!(done.files[0], a1);
        assert_eq!(done.files[1].path, "B1");
        let mut changed = done.files.clone();
        changed[0].revision += 1;
        assert_ne!(done.files, changed);
    }

    #[test]
    fn escritura_fallida_conflicto_o_respuesta_invalida_detienen_el_lote() {
        let path = std::env::temp_dir().join(format!(
            "agm-cierre-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut doc = edited();
        let p = doc.prepare_save(SaveOpts::default()).unwrap();
        let mut step = Some(Next::Batch(plan(CloseTarget::Window).choose(2).unwrap()));
        editor::save_local(&path, b"original", None, true).unwrap();
        let failure =
            editor::save_local_with(&path, &p.bytes, doc.base().as_deref(), false, &|| {
                Err(std::io::Error::other("fallo antes de reemplazar"))
            });
        assert!(matches!(failure, Err(SaveError::Io(_))));
        assert_eq!(std::fs::read(&path).unwrap(), b"original");
        std::fs::write(&path, b"externo").unwrap();
        let conflict = editor::save_local(&path, &p.bytes, doc.base().as_deref(), false);
        assert!(matches!(conflict, Err(SaveError::Conflict(_))));
        assert_eq!(std::fs::read(&path).unwrap(), b"externo");
        std::fs::remove_file(path).unwrap();
        for result in [
            failure,
            conflict.clone(),
            Ok(WriteOk {
                size: 0,
                sha256: String::new(),
            }),
        ] {
            let mut next = step.clone();
            assert!(finish_write(&mut doc, &p, result, &mut next).is_err());
            assert!(next.is_none() && doc.dirty && doc.can_undo());
        }
        step = Some(Next::Close);
        assert!(finish_write(&mut doc, &p, conflict, &mut step).is_err());
        assert_eq!(step, Some(Next::Close));
    }

    #[test]
    fn editar_mientras_se_guarda_cancela_el_cierre_incluso_con_write_ok() {
        let mut doc = edited();
        let p = doc.prepare_save(SaveOpts::default()).unwrap();
        let mut next = Some(Next::Batch(
            plan(CloseTarget::Detach("A".into())).choose(2).unwrap(),
        ));
        doc.insert(0, "+").unwrap();
        finish_write(&mut doc, &p, Ok(write_ok(&p)), &mut next).unwrap();
        assert!(next.is_none() && doc.dirty);
        assert_eq!(doc.text(), "+*original");
    }

    #[test]
    fn convertir_a_utf8_actualiza_solo_la_revision_autorizada() {
        for concurrent in [false, true] {
            let mut doc = Document::from_bytes(b"caf\xe9", false, 4);
            assert_eq!(doc.encoding, Encoding::Windows1252);
            doc.insert(0, "⛄").unwrap();
            assert!(matches!(
                doc.prepare_save(SaveOpts::default()),
                Err(SaveError::Unmappable(_))
            ));
            let mut next = Some(Next::Batch(plan(CloseTarget::Window).choose(2).unwrap()));
            if concurrent {
                doc.insert(0, "+").unwrap();
            }
            convert_utf8(&mut doc, &mut next).unwrap();
            let Some(Next::Batch(step)) = next else {
                panic!()
            };
            assert_eq!(
                step.current().unwrap().revision == doc.revision(),
                !concurrent
            );
            if !concurrent {
                let step = saved(step, &mut doc);
                assert_eq!(step.current().unwrap().path, "A2");
                assert!(!doc.dirty);
            }
        }
    }
}
