//! `InputGate`: puerta de entrada de texto por VENTANA (story 19, FR-25 c; sustituye al `static INPUT_BLOCKED`).
//!
//! Con la paleta (u otro modal) abierta el terminal sigue enfocado y Windows le entrega el texto por WM_CHAR/IME
//! (teclas muertas, AltGr, composición): mientras el gate esté cerrado `TermView` lo descarta en vez de escribirlo a
//! la PTY. Cada ventana tiene su gate (contador en un `Rc<Cell>`), así que un modal en una ventana no enmudece a otra.
//! El modal toma un [`ModalGuard`]; su `Drop` libera el gate, salga el modal por Esc/Enter, por otro camino o porque la
//! vista se destruya (incluso desenrollando un `panic`): no hay un "desbloquear" que se pueda olvidar.
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Texto que el terminal recibe por WM_CHAR/IME mientras hay un modal abierto y que NO debe escribir a la PTY.
pub enum ModalText<'a> {
    /// Texto confirmado (tecla muerta ya compuesta, AltGr, IME).
    Commit(&'a str),
    /// Texto en composición (preedit) o vacío para limpiarlo.
    Preedit(&'a str),
}

/// Receptor del texto desviado: el modal (p. ej. la paleta) lo consume con su propio `EntityInputHandler`.
pub type ModalSink = Rc<dyn Fn(ModalText<'_>, &mut gpui::App)>;

#[derive(Clone, Default)]
pub struct InputGate {
    count: Rc<Cell<u32>>,
    sink: Rc<RefCell<Option<ModalSink>>>,
    /// Generación del gate (story 52): `reset` la sube y los guards anteriores dejan de contar al soltarse.
    epoch: Rc<Cell<u32>>,
}

/// Mientras exista, el gate está cerrado. Liberar = soltarlo.
#[must_use = "el gate se libera al soltar el guard: guárdalo mientras el modal esté abierto"]
pub struct ModalGuard {
    count: Rc<Cell<u32>>,
    /// Si este guard registró el receptor de texto, lo retira al soltarse.
    sink: Option<Rc<RefCell<Option<ModalSink>>>>,
    epoch: Rc<Cell<u32>>,
    /// Generación en la que nació: si `reset` ya la cambió, soltarlo no resta (el contador ya se puso a 0).
    born: u32,
}

impl InputGate {
    pub fn new() -> Self {
        Self::default()
    }

    /// Cierra el gate hasta que se suelte el guard devuelto (admite varios modales a la vez: es un contador).
    pub fn block(&self) -> ModalGuard {
        self.count.set(self.count.get().saturating_add(1));
        ModalGuard {
            count: self.count.clone(),
            sink: None,
            epoch: self.epoch.clone(),
            born: self.epoch.get(),
        }
    }

    /// Como [`block`](Self::block), y además el texto WM_CHAR/IME que el terminal descartaría se entrega a `sink`
    /// (el modal lo consume en vez de que se pierda; sigue sin llegar a tmux). El receptor se retira al soltar el guard.
    pub fn block_with(&self, sink: ModalSink) -> ModalGuard {
        let mut g = self.block();
        *self.sink.borrow_mut() = Some(sink);
        g.sink = Some(self.sink.clone());
        g
    }

    /// «Recuperar terminal» (story 52, FR-37): abre el gate por la fuerza (contador a 0, receptor de texto retirado) y sube la
    /// `epoch` para que el `Drop` de los guards que aún vivan no reste de más. Devuelve cuántos guards seguían contando: si el
    /// llamante ya canceló por sus dueños a todos los modales (ver [`RESET_OWNERS`]) y aun así es > 0, es una FUGA (guard sin
    /// dueño vivo) y debe registrarse.
    pub fn reset(&self) -> u32 {
        let leaked = self.count.replace(0);
        self.sink.borrow_mut().take();
        self.epoch.set(self.epoch.get().wrapping_add(1));
        leaked
    }

    /// Generación actual (sube con cada [`reset`](Self::reset)).
    pub fn epoch(&self) -> u32 {
        self.epoch.get()
    }

    /// Guards vivos que cierran el gate ahora mismo.
    pub fn holders(&self) -> u32 {
        self.count.get()
    }

    /// `true` si algún modal de esta ventana tiene el gate cerrado.
    pub fn blocked(&self) -> bool {
        self.count.get() > 0
    }

    /// `true` si el modal abierto consume el texto desviado.
    pub fn has_sink(&self) -> bool {
        self.sink.borrow().is_some()
    }

    /// Entrega texto al modal; `false` si no hay receptor (el texto se descarta, como en la story 19).
    pub fn deliver(&self, t: ModalText<'_>, cx: &mut gpui::App) -> bool {
        let s = self.sink.borrow().clone();
        match s {
            Some(f) => {
                f(t, cx);
                true
            }
            None => false,
        }
    }
}

impl Drop for ModalGuard {
    fn drop(&mut self) {
        if self.epoch.get() != self.born {
            return; // un `reset` ya liberó el gate (y retiró el receptor): no restar de más ni quitar el de otro modal
        }
        self.count.set(self.count.get().saturating_sub(1));
        if let Some(s) = self.sink.take() {
            s.borrow_mut().take();
        }
    }
}

/// Dueños de cada sitio que construye un [`ModalGuard`] (`.block()`/`.block_with(`), por archivo de `src/`: `(archivo, nº de
/// sitios, quién lo cancela en «Recuperar terminal»)`. El test `todo_constructor_de_guard_tiene_dueno_de_recuperacion` falla
/// si aparece un constructor nuevo sin registrar aquí (story 52, AC4: ningún camino de bloqueo sin salida).
#[allow(dead_code)] // documentación ejecutable: la lee el test de AC4
pub const RESET_OWNERS: &[(&str, usize, &str)] = &[
    ("code_view/editing.rs", 1, "CodeView::dismiss_dialog (recuperar y al ocultarse el visor)"),
    ("tree_view/ops.rs", 1, "TreeView::dismiss_modals (recuperar y al ocultarse el árbol)"),
    ("tree_view/menu.rs", 1, "TreeView::dismiss_modals (cierra el menú contextual)"),
    ("term_view/paste.rs", 2, "TermView::recover (menú contextual del terminal, story 60; también Esc, clic fuera y perder el foco; y confirmación de pegado multilínea, story 158: Intro/Esc/clic)"),
    ("tabs/close_recover.rs", 3, "WorkspaceView::recover_overlays: selector de carpeta (pick_guard, con tope) y confirmaciones de cierre (story 67, 165)"),
    ("tabs/menus.rs", 2, "WorkspaceView::recover_overlays: menú Archivo y menú Ayuda (story 67)"),
    ("tabs/rename.rs", 1, "WorkspaceView::recover_overlays: menú contextual de la pestaña (story 115)"),
    ("tabs/links_palette.rs", 1, "WorkspaceView::recover_overlays: paleta (story 67)"),
    ("tabs/history_glue.rs", 1, "WorkspaceView::recover_overlays: selector de historial (story 154)"),
    ("tabs/git_review.rs", 1, "WorkspaceView::recover_overlays: revisión Git (story 179)"),
    ("tabs/android/actions.rs", 1, "WorkspaceView::recover_overlays: confirmación Android (story 190)"),
    ("tabs/diag_glue.rs", 1, "WorkspaceView::recover_overlays: estado de los agentes (story 176)"),
    ("tabs/prompts.rs", 1, "WorkspaceView::recover_overlays: diálogo de valor/confirmación de plantilla (story 156)"),
    ("tabs/queue_glue.rs", 2, "WorkspaceView::recover_overlays: diálogo Enviar a… y editor de cola (story 165)"),
    ("tabs/tasks_glue.rs", 1, "WorkspaceView::recover_overlays: diálogo de ejecución/confianza de tarea (story 162)"),
    ("tabs/panes_ops.rs", 2, "WorkspaceView::recover_overlays: confirmaciones de cierre de panel (story 67, 165)"),
    ("tabs/layout_glue.rs", 2, "WorkspaceView::recover_overlays: diálogos de guardar/aplicar plantilla de layout (story 163)"),
    ("tabs/script.rs", 1, "hook de test `orphan` (AC2), que libera `InputGate::reset`"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_guard_cierra_y_al_soltarlo_libera() {
        let g = InputGate::new();
        assert!(!g.blocked());
        let m = g.block();
        assert!(g.blocked());
        drop(m);
        assert!(!g.blocked());
    }

    #[test]
    fn varios_modales_son_un_contador() {
        let g = InputGate::new();
        let (a, b) = (g.block(), g.block());
        drop(a);
        assert!(g.blocked(), "queda el segundo modal");
        drop(b);
        assert!(!g.blocked());
    }

    #[test]
    fn un_modal_en_una_ventana_no_enmudece_a_la_otra() {
        let (w1, w2) = (InputGate::new(), InputGate::new());
        let _m = w1.block();
        assert!(w1.blocked());
        assert!(!w2.blocked(), "la otra ventana sigue recibiendo entrada");
        // clones del mismo gate (los TermView de una ventana) ven lo mismo
        assert!(w1.clone().blocked());
    }

    #[test]
    fn se_libera_si_el_modal_se_destruye_sin_pasar_por_esc_o_con_panic() {
        let g = InputGate::new();
        // el modal vive dentro de una estructura que se destruye sin cerrarlo "a mano"
        struct Palette {
            _guard: ModalGuard,
        }
        let mut p = Some(Palette { _guard: g.block() });
        assert!(g.blocked());
        p.take(); // `self.palette = None` por cualquier camino
        assert!(p.is_none() && !g.blocked());
        // panic con el modal abierto: el desenrollado suelta el guard
        let g2 = g.clone();
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
            let _guard = g2.block();
            assert!(g2.blocked());
            panic!("la vista falla con el modal abierto");
        }));
        assert!(r.is_err());
        assert!(!g.blocked(), "el panic no deja el terminal mudo");
    }

    #[test]
    fn reset_abre_el_gate_y_los_guards_viejos_no_restan_de_mas() {
        let g = InputGate::new();
        let (e0, old) = (g.epoch(), g.block_with(Rc::new(|_t, _cx| {})));
        assert_eq!(g.holders(), 1);
        assert_eq!(g.reset(), 1, "había una fuga sin dueño");
        assert!(!g.blocked() && !g.has_sink() && g.epoch() != e0);
        // un modal nuevo tras el reset cierra el gate; soltar el guard VIEJO no lo abre ni le quita su receptor
        let new = g.block_with(Rc::new(|_t, _cx| {}));
        drop(old);
        assert!(
            g.blocked() && g.has_sink(),
            "el guard anterior al reset no afecta al nuevo"
        );
        drop(new);
        assert!(!g.blocked() && !g.has_sink());
        assert_eq!(g.reset(), 0, "sin fugas");
    }

    #[test]
    fn todo_constructor_de_guard_tiene_dueno_de_recuperacion() {
        fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, out);
                } else if p.extension().is_some_and(|x| x == "rs") {
                    out.push(p);
                }
            }
        }
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        walk(&src, &mut files);
        let mut found = 0;
        for f in files {
            let rel = f
                .strip_prefix(&src)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            if rel == "input_gate.rs" {
                continue;
            }
            let text = std::fs::read_to_string(&f).unwrap();
            // solo código (se ignoran líneas de comentario)
            let n: usize = text
                .lines()
                .filter(|l| !l.trim_start().starts_with("//"))
                .map(|l| l.matches(".block()").count() + l.matches(".block_with(").count())
                .sum();
            let reg = RESET_OWNERS
                .iter()
                .find(|(f, _, _)| *f == rel)
                .map_or(0, |(_, n, _)| *n);
            assert_eq!(n, reg, "{rel}: {n} constructores de ModalGuard y {reg} registrados en RESET_OWNERS (cada uno necesita un dueño que lo cancele en «Recuperar terminal»)");
            found += n;
        }
        assert_eq!(found, RESET_OWNERS.iter().map(|(_, n, _)| n).sum::<usize>());
    }

    #[test]
    fn el_receptor_de_texto_vive_lo_que_el_guard() {
        let g = InputGate::new();
        assert!(!g.has_sink());
        let m = g.block_with(Rc::new(|_t, _cx| {}));
        assert!(g.blocked() && g.has_sink());
        drop(m);
        assert!(
            !g.blocked() && !g.has_sink(),
            "soltar el guard retira el receptor"
        );
        // un guard sin receptor no retira el de otro modal
        let m2 = g.block_with(Rc::new(|_t, _cx| {}));
        let plain = g.block();
        drop(plain);
        assert!(g.has_sink());
        drop(m2);
        assert!(!g.has_sink());
    }
}
