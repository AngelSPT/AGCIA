//! Estados vacíos del árbol (story 24, FR-22): qué mostrar según lo que informó el listado. Lógica pura; el pintado
//! vive en `agm-ui::empty_state`.

/// Acción que se indica cuando falta el helper en WSL.
pub const INSTALL_HELPER: &str = "scripts/install-helper.sh";
/// Acción que se indica cuando faltan los hooks de AGCIA en `~/.claude/settings.json` (story 29).
pub const INSTALL_HOOKS: &str = "~/.local/bin/agm-helper install-hooks";

/// Etiquetas de la banda de «sesión terminada» (QA 24 D5): en un panel `claude` la primera (primaria, con foco) continúa la
/// conversación (`claude --continue`) y la segunda abre `claude` limpio; en bash hay una sola.
pub const CONTINUE: &str = "Continuar conversación";
pub const NEW_CHAT: &str = "Nueva conversación";
pub const START: &str = "Iniciar sesión";

pub fn session_actions(bash: bool) -> Vec<&'static str> {
    if bash { vec![START] } else { vec![CONTINUE, NEW_CHAT] }
}

/// Marca única por lanzamiento (QA 24 D8): 16 hex aleatorios, distintos en cada spawn/respawn de un panel. La app solo
/// reacciona a la línea con SU marca, así un programa no puede falsificarla y cada muerte real dibuja una línea nueva.
pub fn new_nonce() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
    format!("{:016x}", h.finish())
}

/// Texto que tmux dibuja al pie de un panel cuyo proceso murió (`remain-on-exit-format`, S47), con la marca `nonce`. ASCII a
/// propósito (viaja por la línea de órdenes de `wsl.exe`). `pane_dead_status` va vacío si el proceso murió por señal.
pub fn dead_format(nonce: &str) -> String {
    format!("[agm:{nonce}] proceso terminado (codigo #{{pane_dead_status}}#{{?pane_dead_signal, senal #{{pane_dead_signal}},}})")
}

/// ¿La línea que dibuja tmux con la marca `nonce` dice que el proceso del panel murió? `None`: no (una línea con otra marca
/// es de un programa o de un lanzamiento anterior y se ignora). `Some(código)`: sí; el código es el del proceso, y `None` si
/// murió por señal.
pub fn parse_dead(text: &str, nonce: &str) -> Option<Option<i32>> {
    let mark = format!("[agm:{nonce}] proceso terminado (codigo ");
    let rest = &text[text.find(&mark)? + mark.len()..];
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    Some(digits.parse().ok())
}

/// Mensaje de la banda de «sesión terminada».
pub fn dead_message(code: Option<i32>) -> String {
    match code {
        Some(c) => format!("Proceso terminado · código {c}"),
        None => "Proceso terminado".to_string(),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TreeState {
    /// Listado correcto y sin entradas.
    Empty,
    /// El helper no está instalado (o es de otra versión): la acción es `scripts/install-helper.sh`.
    HelperMissing,
    /// La carpeta no se puede leer (no existe, sin permisos, el helper se cayó): mensaje del origen.
    Unreadable(String),
}

/// ¿El error del listado indica que falta el helper? Los mensajes de `helper_client`/`tree` que remiten a
/// `scripts/install-helper.sh` son exactamente los de «falta», «antiguo» y «protocolo distinto».
pub fn helper_missing(error: &str) -> bool {
    error.contains(INSTALL_HELPER) || error.starts_with("E/S del helper")
}

/// Estado vacío del árbol, si lo hay. `error`: último error del listado; `loaded`: ya llegó el primer listado;
/// `entries`: entradas del modelo.
pub fn tree_state(error: Option<&str>, loaded: bool, entries: usize) -> Option<TreeState> {
    // Con entradas cargadas un error pasajero (helper reintentando, fallo del Watch) NO borra la lista: solo cambia la
    // cabecera. El estado de error aplica únicamente si no hay nada que mostrar (QA 24 D2).
    if entries > 0 {
        return None;
    }
    match error {
        Some(e) if helper_missing(e) => Some(TreeState::HelperMissing),
        Some(e) => Some(TreeState::Unreadable(e.to_string())),
        None if loaded => Some(TreeState::Empty),
        None => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::helper_client::HelperError;

    #[test]
    fn la_linea_de_tmux_da_el_codigo_real() {
        let n = "abc123";
        assert_eq!(parse_dead("ERROR-FINAL\n[agm:abc123] proceso terminado (codigo 3)", n), Some(Some(3)));
        assert_eq!(parse_dead("[agm:abc123] proceso terminado (codigo 0)   ", n), Some(Some(0)));
        assert_eq!(parse_dead("[agm:abc123] proceso terminado (codigo , senal 9)", n), Some(None));
        assert_eq!(parse_dead("linea normal", n), None);
        // D8: otra marca (programa o lanzamiento anterior) no cuenta.
        assert_eq!(parse_dead("[agm:otra] proceso terminado (codigo 3)", n), None);
        assert_eq!(parse_dead("[agm] proceso terminado (codigo 3)", n), None);
        assert_ne!(new_nonce(), new_nonce());
        assert!(dead_format(n).starts_with("[agm:abc123] proceso terminado"));
        assert_eq!(dead_message(Some(3)), "Proceso terminado · código 3");
    }

    #[test]
    fn la_banda_ofrece_continuar_primero_en_claude_y_una_accion_en_bash() {
        assert_eq!(session_actions(false), vec![CONTINUE, NEW_CHAT]);
        assert_eq!(session_actions(true), vec![START]);
    }

    #[test]
    fn el_error_de_helper_ausente_se_reconoce() {
        let e = HelperError::NoHello.to_string();
        assert_eq!(tree_state(Some(&e), false, 0), Some(TreeState::HelperMissing));
        let p = HelperError::ProtoMismatch { app: 1, helper: 2, helper_version: "0.0.1".into() }.to_string();
        assert!(helper_missing(&p));
    }

    #[test]
    fn otros_errores_son_carpeta_ilegible() {
        let s = tree_state(Some("carpeta inexistente: /tmp/x"), false, 0);
        assert_eq!(s, Some(TreeState::Unreadable("carpeta inexistente: /tmp/x".into())));
    }

    #[test]
    fn vacio_solo_tras_cargar_y_sin_entradas() {
        assert_eq!(tree_state(None, false, 0), None, "cargando no es vacío");
        assert_eq!(tree_state(None, true, 0), Some(TreeState::Empty));
        assert_eq!(tree_state(None, true, 3), None);
    }

    /// QA 24 D2: un error pasajero con entradas cargadas conserva la lista.
    #[test]
    fn un_error_con_entradas_no_borra_la_lista() {
        assert_eq!(tree_state(Some("el helper se desconectó; reintentando…"), true, 50), None);
        assert_eq!(tree_state(Some("sin vigilancia de cambios: x"), true, 1), None);
        let e = HelperError::NoHello.to_string();
        assert_eq!(tree_state(Some(&e), true, 5), None);
        assert!(tree_state(Some("carpeta inexistente: /x"), true, 0).is_some());
    }

    /// QA 24: el error REAL de un helper que no existe (binario inexistente, EOF antes del Hello) lleva al estado
    /// «helper no instalado», no a «carpeta ilegible».
    #[test]
    fn el_helper_real_ausente_lleva_a_helper_no_instalado() {
        let e = crate::helper_client::HelperClient::spawn_isolated("/nonexistent/agm-helper-qa24", "qa24").err().expect("debe fallar");
        let msg = e.to_string();
        assert_eq!(tree_state(Some(&msg), false, 0), Some(TreeState::HelperMissing), "error real: {msg}");
    }
}
