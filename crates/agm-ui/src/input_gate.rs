//! `InputGate`: puerta de entrada de texto por VENTANA (story 19, FR-25 c; sustituye al `static INPUT_BLOCKED`).
//!
//! Con la paleta (u otro modal) abierta el terminal sigue enfocado y Windows le entrega el texto por WM_CHAR/IME
//! (teclas muertas, AltGr, composición): mientras el gate esté cerrado `TermView` lo descarta en vez de escribirlo a
//! la PTY. Cada ventana tiene su gate (contador en un `Rc<Cell>`), así que un modal en una ventana no enmudece a otra.
//! El modal toma un [`ModalGuard`]; su `Drop` libera el gate, salga el modal por Esc/Enter, por otro camino o porque la
//! vista se destruya (incluso desenrollando un `panic`): no hay un "desbloquear" que se pueda olvidar.
use std::cell::Cell;
use std::rc::Rc;

#[derive(Clone, Default)]
pub struct InputGate(Rc<Cell<u32>>);

/// Mientras exista, el gate está cerrado. Liberar = soltarlo.
#[must_use = "el gate se libera al soltar el guard: guárdalo mientras el modal esté abierto"]
pub struct ModalGuard(Rc<Cell<u32>>);

impl InputGate {
    pub fn new() -> Self {
        Self::default()
    }

    /// Cierra el gate hasta que se suelte el guard devuelto (admite varios modales a la vez: es un contador).
    pub fn block(&self) -> ModalGuard {
        self.0.set(self.0.get().saturating_add(1));
        ModalGuard(self.0.clone())
    }

    /// `true` si algún modal de esta ventana tiene el gate cerrado.
    pub fn blocked(&self) -> bool {
        self.0.get() > 0
    }
}

impl Drop for ModalGuard {
    fn drop(&mut self) {
        self.0.set(self.0.get().saturating_sub(1));
    }
}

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
        let p = Some(Palette { _guard: g.block() });
        assert!(g.blocked());
        let mut p = p;
        p = None; // `self.palette = None` por cualquier camino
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
}
