//! Estados vacíos del árbol (story 24, FR-22): qué mostrar según lo que informó el listado. Lógica pura; el pintado
//! vive en `agm-ui::empty_state`.

/// Acción que se indica cuando falta el helper en WSL.
pub const INSTALL_HELPER: &str = "scripts/install-helper.sh";
/// Acción que se indica cuando faltan los hooks de AGCIA en `~/.claude/settings.json` (story 29).
pub const INSTALL_HOOKS: &str = "~/.local/bin/agm-helper install-hooks";

/// Etiquetas de la banda de «sesión terminada». La acción primaria requiere una conversación identificada.
pub const CONTINUE: &str = "Continuar conversación";
pub const HISTORY: &str = "Historial";
pub const NEW_CHAT: &str = "Nueva conversación";
pub const START: &str = "Iniciar sesión";
/// Acción explícita para lanzar `claude` en un panel nuevo de la carpeta (story 40, FR-27).
pub const CLAUDE_HERE: &str = "Abrir Claude aquí";
/// Acción explícita para lanzar Antigravity (`agy`) en un panel nuevo de la carpeta.
pub const ANTIGRAVITY_HERE: &str = "Abrir Antigravity aquí";
/// Acción explícita para lanzar Codex (`codex`) en un panel nuevo de la carpeta.
pub const CODEX_HERE: &str = "Abrir Codex aquí";
/// Acción explícita para lanzar OpenCode (`opencode`) en un panel nuevo de la carpeta.
pub const OPENCODE_HERE: &str = "Abrir OpenCode aquí";

pub fn session_actions(bash: bool, has_id: bool) -> &'static [&'static str] {
    if bash {
        &[
            START,
            CLAUDE_HERE,
            ANTIGRAVITY_HERE,
            CODEX_HERE,
            OPENCODE_HERE,
        ]
    } else if has_id {
        &[CONTINUE, HISTORY, NEW_CHAT]
    } else {
        &[HISTORY, NEW_CHAT]
    }
}

/// Marca única por lanzamiento (QA 24 D8): 16 hex aleatorios, distintos en cada spawn/respawn de un panel. La app solo
/// reacciona a la línea con SU marca, así un programa no puede falsificarla y cada muerte real dibuja una línea nueva.
pub fn new_nonce() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0),
    );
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

/// El mensaje del proveedor puede quedar fuera de la rejilla tras redimensionar.
/// `attempt` indica si se solicitó reanudar y, en ese caso, si había un ID válido.
pub fn ended_message(code: Option<i32>, attempt: Option<bool>) -> String {
    let reason = match (code, attempt) {
        (Some(0), _) | (_, None) => return dead_message(code),
        (_, Some(false)) => "Falta un identificador para reanudar.",
        (_, Some(true)) => "No se pudo reanudar o el agente terminó con error.",
    };
    let shortcut = crate::shortcuts::effective(crate::shortcuts::SESSION_HISTORY);
    let status = code.map_or_else(String::new, |n| format!(" · código {n}"));
    format!("{reason} Elige otra sesión en Historial ({shortcut}){status}")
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

/// Máquina de estados de la detección de «panel muerto» (S47/D8), pura y sin temporizadores: decide cuándo consultar a tmux
/// `#{pane_dead}` y qué reprogramar. Un evento que llega con una consulta en vuelo NO se pierde (`again` -> `regrid`).
#[derive(Debug, Default)]
pub struct DeadWatch {
    pub dead: bool,
    pending: bool,
    again: bool,
    alive_seen: bool,
    last: Option<std::time::Instant>,
    retried: bool,
    recheck: bool,
    respawn_wait: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    Idle,
    /// Lanzar la consulta a tmux (en un hilo de fondo) y devolver su resultado a [`DeadWatch::result`].
    Query,
    /// Reprogramar UNA vez: pasado el tiempo, llamar a [`DeadWatch::recheck_fired`] y volver a mirar la rejilla.
    RecheckAfter(std::time::Duration),
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    None,
    /// El panel murió (código real si se conoce): mostrar la banda.
    Died(Option<i32>),
    /// El panel está vivo otra vez: ocultar la banda.
    Revived,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Resolved {
    pub outcome: Outcome,
    /// Reintento único tras un fallo de la consulta: pasado el tiempo, llamar a [`DeadWatch::retry_fired`] y volver a mirar.
    pub retry_after: Option<std::time::Duration>,
    /// Llegó algo mientras la consulta estaba en vuelo: volver a mirar la rejilla ya.
    pub regrid: bool,
}

const MIN_GAP: std::time::Duration = std::time::Duration::from_secs(1);

impl DeadWatch {
    /// Cada relanzamiento tiene un nonce nuevo. Mientras tmux responde no consultar el proceso anterior.
    pub fn begin_respawn(&mut self) {
        *self = Self {
            respawn_wait: true,
            ..Self::default()
        };
    }

    /// El proveedor puede rechazar la conversación sin llegar a pintar una rejilla vacía.
    /// Verificar siempre el proceso nuevo, incluso si el anterior murió hace < MIN_GAP.
    pub fn finish_respawn(&mut self, ok: bool, now: std::time::Instant) -> Step {
        self.respawn_wait = false;
        if ok {
            self.query(now)
        } else {
            self.dead = true;
            Step::Idle
        }
    }

    /// Se vio la rejilla: `found` = línea con la marca de este lanzamiento (y su código).
    pub fn grid(&mut self, found: Option<Option<i32>>, now: std::time::Instant) -> Step {
        if found.is_none() {
            self.alive_seen = false;
        }
        // La línea es solo una pista: se confirma con tmux; con el panel ya muerto se confirma de nuevo si la línea sale de la
        // pantalla (¿revivió?).
        if (found.is_some() && !self.dead && !self.alive_seen) || (self.dead && found.is_none()) {
            self.query(now)
        } else {
            Step::Idle
        }
    }

    /// Consulta pedida sin mirar la rejilla (al enganchar el panel: ya podía estar muerto de una ejecución anterior).
    pub fn query(&mut self, now: std::time::Instant) -> Step {
        if self.respawn_wait {
            return Step::Idle;
        }
        if self.pending {
            self.again = true;
            return Step::Idle;
        }
        if let Some(el) = self
            .last
            .map(|t| now.saturating_duration_since(t))
            .filter(|e| *e < MIN_GAP)
        {
            if self.recheck {
                return Step::Idle;
            }
            self.recheck = true;
            return Step::RecheckAfter(MIN_GAP - el);
        }
        self.pending = true;
        self.last = Some(now);
        Step::Query
    }

    pub fn recheck_fired(&mut self) {
        self.recheck = false;
    }

    pub fn retry_fired(&mut self) {
        self.last = None;
    }

    /// Resultado de la consulta (`Some((muerto, código))`, `None` si falló).
    pub fn result(
        &mut self,
        r: Option<(bool, Option<i32>)>,
        found: Option<Option<i32>>,
    ) -> Resolved {
        self.pending = false;
        let regrid = std::mem::take(&mut self.again);
        let mut out = Resolved {
            outcome: Outcome::None,
            retry_after: None,
            regrid,
        };
        match r {
            Some((true, status)) if !self.dead => {
                self.retried = false;
                self.dead = true;
                out.outcome = Outcome::Died(status.or(found.flatten()));
            }
            Some((false, _)) if self.dead => {
                self.retried = false;
                self.dead = false;
                out.outcome = Outcome::Revived;
            }
            Some((false, _)) => {
                self.retried = false;
                if found.is_some() {
                    self.alive_seen = true;
                }
            }
            Some(_) => self.retried = false,
            None if !self.retried => {
                self.retried = true;
                out.retry_after = Some(MIN_GAP);
            }
            None => self.retried = false,
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::helper_client::HelperError;

    #[test]
    fn la_linea_de_tmux_da_el_codigo_real() {
        let n = "abc123";
        assert_eq!(
            parse_dead("ERROR-FINAL\n[agm:abc123] proceso terminado (codigo 3)", n),
            Some(Some(3))
        );
        assert_eq!(
            parse_dead("[agm:abc123] proceso terminado (codigo 0)   ", n),
            Some(Some(0))
        );
        assert_eq!(
            parse_dead("[agm:abc123] proceso terminado (codigo , senal 9)", n),
            Some(None)
        );
        assert_eq!(parse_dead("linea normal", n), None);
        // D8: otra marca (programa o lanzamiento anterior) no cuenta.
        assert_eq!(
            parse_dead("[agm:otra] proceso terminado (codigo 3)", n),
            None
        );
        assert_eq!(parse_dead("[agm] proceso terminado (codigo 3)", n), None);
        assert_ne!(new_nonce(), new_nonce());
        assert!(dead_format(n).starts_with("[agm:abc123] proceso terminado"));
        assert_eq!(dead_message(Some(3)), "Proceso terminado · código 3");
    }

    #[test]
    fn fallo_de_reanudacion_visible_sin_depender_de_la_rejilla() {
        let missing = ended_message(Some(1), Some(false));
        assert!(missing.contains("Falta un identificador"));
        let failed = ended_message(Some(23), Some(true));
        assert!(failed.contains("No se pudo reanudar"));
        assert!(failed.contains("Historial") && failed.contains("código 23"));
        assert_eq!(ended_message(Some(0), Some(true)), dead_message(Some(0)));
        assert_eq!(ended_message(Some(1), None), dead_message(Some(1)));
    }

    #[test]
    fn la_banda_ofrece_continuar_solo_con_identificador() {
        assert_eq!(session_actions(false, true), &[CONTINUE, HISTORY, NEW_CHAT]);
        assert_eq!(session_actions(false, false), &[HISTORY, NEW_CHAT]);
        assert_eq!(session_actions(true, true)[0], START);
        assert!(!session_actions(true, true).contains(&CONTINUE));
    }

    #[test]
    fn el_error_de_helper_ausente_se_reconoce() {
        let e = HelperError::NoHello.to_string();
        assert_eq!(
            tree_state(Some(&e), false, 0),
            Some(TreeState::HelperMissing)
        );
        let p = HelperError::ProtoMismatch {
            app: 1,
            helper: 2,
            helper_version: "0.0.1".into(),
        }
        .to_string();
        assert!(helper_missing(&p));
    }

    #[test]
    fn otros_errores_son_carpeta_ilegible() {
        let s = tree_state(Some("carpeta inexistente: /tmp/x"), false, 0);
        assert_eq!(
            s,
            Some(TreeState::Unreadable("carpeta inexistente: /tmp/x".into()))
        );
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
        assert_eq!(
            tree_state(Some("el helper se desconectó; reintentando…"), true, 50),
            None
        );
        assert_eq!(
            tree_state(Some("sin vigilancia de cambios: x"), true, 1),
            None
        );
        let e = HelperError::NoHello.to_string();
        assert_eq!(tree_state(Some(&e), true, 5), None);
        assert!(tree_state(Some("carpeta inexistente: /x"), true, 0).is_some());
    }

    /// QA 24: el error REAL de un helper que no existe (binario inexistente, EOF antes del Hello) lleva al estado
    /// «helper no instalado», no a «carpeta ilegible».
    #[test]
    fn el_helper_real_ausente_lleva_a_helper_no_instalado() {
        let e = crate::helper_client::HelperClient::spawn_isolated(
            "/nonexistent/agm-helper-qa24",
            "qa24",
        )
        .err()
        .expect("debe fallar");
        let msg = e.to_string();
        assert_eq!(
            tree_state(Some(&msg), false, 0),
            Some(TreeState::HelperMissing),
            "error real: {msg}"
        );
    }

    use std::time::{Duration, Instant};

    #[test]
    fn rechazo_inmediato_tras_reanudar_vuelve_a_mostrar_la_banda() {
        let mut watch = DeadWatch::default();
        let now = Instant::now();
        assert_eq!(watch.query(now), Step::Query);
        assert_eq!(
            watch.result(Some((true, Some(1))), None).outcome,
            Outcome::Died(Some(1))
        );
        watch.begin_respawn();
        let soon = now + Duration::from_millis(10);
        assert_eq!(watch.grid(Some(Some(2)), soon), Step::Idle);
        assert_eq!(watch.finish_respawn(true, soon), Step::Query);
        assert_eq!(
            watch.result(Some((true, Some(2))), None).outcome,
            Outcome::Died(Some(2))
        );
        watch.begin_respawn();
        assert_eq!(watch.finish_respawn(false, soon), Step::Idle);
        assert!(watch.dead);
    }

    /// D8 (seguimiento QA 36): la línea de tmux llega mientras la consulta de enganche sigue en vuelo. Antes el evento se
    /// descartaba y, como un panel muerto no vuelve a emitir salida, la banda no aparecía nunca.
    #[test]
    fn la_muerte_con_una_consulta_en_vuelo_no_se_pierde() {
        let t0 = Instant::now();
        let mut w = DeadWatch::default();
        assert_eq!(w.query(t0), Step::Query, "consulta de enganche");
        // La línea llega mientras la consulta (lenta: wsl.exe en frío) sigue en vuelo.
        assert_eq!(
            w.grid(Some(Some(0)), t0 + Duration::from_millis(200)),
            Step::Idle
        );
        // La consulta vuelve (antes de morir el panel -> «vivo»): hay que volver a mirar la rejilla.
        let r = w.result(Some((false, None)), None);
        assert!(r.regrid, "el evento pendiente se re-evalúa");
        // Re-evaluación: la consulta anterior fue hace < 1 s -> se reprograma una vez (no se pierde).
        let now = t0 + Duration::from_millis(400);
        let Step::RecheckAfter(d) = w.grid(Some(Some(0)), now) else {
            panic!("debía reprogramar")
        };
        assert_eq!(
            w.grid(Some(Some(0)), now),
            Step::Idle,
            "una sola reprogramación"
        );
        w.recheck_fired();
        assert_eq!(w.grid(Some(Some(0)), now + d), Step::Query);
        assert_eq!(
            w.result(Some((true, Some(0))), Some(Some(0))).outcome,
            Outcome::Died(Some(0))
        );
        assert!(w.dead);
    }

    /// D9: panel muerto SIN línea de tmux (no hay salida que avise). La consulta que programa la orden (Enter) lo rescata:
    /// `query` sin rejilla -> consulta -> `pane_dead=1` -> banda, sin código; con el panel vivo no pasa nada.
    #[test]
    fn un_panel_muerto_sin_linea_se_rescata_con_la_consulta_de_la_orden() {
        let t0 = Instant::now();
        let mut w = DeadWatch::default();
        assert_eq!(w.query(t0), Step::Query);
        let r = w.result(Some((true, None)), None);
        assert_eq!(r.outcome, Outcome::Died(None));
        assert!(w.dead);
        // Con el panel vivo: nada.
        let mut v = DeadWatch::default();
        assert_eq!(v.query(t0), Step::Query);
        assert_eq!(v.result(Some((false, None)), None).outcome, Outcome::None);
        assert!(!v.dead);
        // Una ráfaga de Enter no acumula consultas: con una en vuelo, las demás se pliegan en una re-evaluación.
        assert_eq!(v.query(t0 + Duration::from_secs(5)), Step::Query);
        assert_eq!(v.query(t0 + Duration::from_secs(5)), Step::Idle);
    }

    #[test]
    fn un_fallo_de_la_consulta_se_reintenta_una_vez() {
        let t0 = Instant::now();
        let mut w = DeadWatch::default();
        assert_eq!(w.grid(Some(Some(3)), t0), Step::Query);
        let r = w.result(None, Some(Some(3)));
        assert_eq!(r.retry_after, Some(Duration::from_secs(1)));
        w.retry_fired();
        assert_eq!(
            w.grid(Some(Some(3)), t0 + Duration::from_secs(1)),
            Step::Query
        );
        let r = w.result(None, Some(Some(3)));
        assert_eq!(r.retry_after, None, "solo un reintento");
    }

    #[test]
    fn una_linea_con_el_panel_vivo_no_repite_la_consulta_y_el_panel_revive() {
        let t0 = Instant::now();
        let mut w = DeadWatch::default();
        assert_eq!(w.grid(Some(None), t0), Step::Query);
        assert_eq!(
            w.result(Some((false, None)), Some(None)).outcome,
            Outcome::None
        );
        assert_eq!(
            w.grid(Some(None), t0 + Duration::from_secs(5)),
            Step::Idle,
            "ya se sabe que está vivo"
        );
        // Muerto de verdad y luego revive (respawn externo): la línea sale de pantalla.
        w.grid(None, t0 + Duration::from_secs(6));
        assert_eq!(
            w.grid(Some(Some(1)), t0 + Duration::from_secs(7)),
            Step::Query
        );
        assert_eq!(
            w.result(Some((true, Some(1))), Some(Some(1))).outcome,
            Outcome::Died(Some(1))
        );
        assert_eq!(w.grid(None, t0 + Duration::from_secs(9)), Step::Query);
        assert_eq!(
            w.result(Some((false, None)), None).outcome,
            Outcome::Revived
        );
    }
}
