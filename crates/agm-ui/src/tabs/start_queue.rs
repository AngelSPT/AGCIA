//! Story 95 (FR-74 b, S254, R64): planificador PURO del arranque escalonado de paneles. Sin GPUI ni temporizadores: el
//! llamador le dice qué paneles están sin arrancar, cuál es la pestaña activa y la hora; él devuelve cuáles arrancar ya.
//!
//! Reglas: los paneles de la pestaña activa arrancan siempre de inmediato; los demás, solo mientras haya menos de `pool`
//! paneles de otras pestañas en estado «arrancando». Un panel sale de ese estado al primer contenido de su PTY
//! (`done`), a los `START_TIMEOUT` (`pump`), al cerrarse (deja de existir: `alive`) o al fallar su apertura (`done`).
//! Cambiar de pestaña no necesita un caso aparte: los paneles de la nueva activa pasan a «inmediatos» y los de la
//! anterior dejan de contar como inmediatos.

use agm_core::layout::PaneId;
use std::time::{Duration, Instant};

/// Paneles de OTRAS pestañas «arrancando» a la vez. Story 97 (R64): la medición de cierre con 10 paneles (n=20 por variante,
/// alternadas) dio NFR-7 con pool 4 = 3 438 ms de mediana y con pool 10 = 2 998 ms (v1.5: 3 246 ms), así que el valor por
/// defecto vuelve a 10 (con ≤ 10 paneles arrancan todos a la vez, como antes de la 95; la pestaña activa sigue siendo la primera
/// de la fila). El mecanismo y `AGM_START_POOL=<n>` se conservan para experimentar con otros valores (`docs/v1-6-resultados.md`).
pub const START_POOL: usize = 10;
/// Tope de permanencia en el pool de un panel que no produce bytes.
pub const START_TIMEOUT: Duration = Duration::from_secs(3);

/// Identidad de un panel: sesión de su pestaña + id dentro de la pestaña.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaneKey {
    pub tab: String,
    pub pane: PaneId,
}

impl PaneKey {
    pub fn new(tab: &str, pane: PaneId) -> PaneKey {
        PaneKey {
            tab: tab.to_string(),
            pane,
        }
    }
}

#[derive(Debug)]
pub struct StartQueue {
    pool: usize,
    inflight: Vec<(PaneKey, Instant)>,
}

impl StartQueue {
    pub fn new(pool: usize) -> StartQueue {
        StartQueue {
            pool,
            inflight: Vec::new(),
        }
    }

    /// Pool efectivo: `AGM_START_POOL` (entero ≥ 1) si está definido; si no, `START_POOL`.
    pub fn from_env() -> StartQueue {
        let pool = std::env::var("AGM_START_POOL")
            .ok()
            .and_then(|v| v.trim().parse::<usize>().ok())
            .filter(|n| *n >= 1)
            .unwrap_or(START_POOL);
        StartQueue::new(pool)
    }

    /// Paneles de pestañas distintas de `active` en estado «arrancando».
    pub fn others_starting(&self, active: &str) -> usize {
        self.inflight
            .iter()
            .filter(|(k, _)| k.tab != active)
            .count()
    }

    /// El panel produjo contenido (o falló su apertura): libera su plaza.
    pub fn done(&mut self, key: &PaneKey) {
        self.inflight.retain(|(k, _)| k != key);
    }

    /// Instante en que caduca la plaza más antigua (para armar UN temporizador solo si hay cola).
    pub fn next_deadline(&self) -> Option<Instant> {
        self.inflight.iter().map(|(_, t)| *t + START_TIMEOUT).min()
    }

    /// Decide qué arrancar. `pending` = paneles aún sin arrancar, en el orden de preferencia entre pestañas no activas.
    /// `alive(k)` dice si un panel «arrancando» sigue existiendo (cierre de pestaña/panel). Devuelve los paneles a arrancar
    /// ya: primero los de la pestaña activa (todos), luego los de las demás hasta llenar el pool.
    pub fn pump(
        &mut self,
        active: &str,
        pending: &[PaneKey],
        alive: impl Fn(&PaneKey) -> bool,
        now: Instant,
    ) -> Vec<PaneKey> {
        self.inflight
            .retain(|(k, t)| alive(k) && now.saturating_duration_since(*t) < START_TIMEOUT);
        let mut go: Vec<PaneKey> = Vec::new();
        for k in pending.iter().filter(|k| k.tab == active) {
            if !go.contains(k) {
                go.push(k.clone());
            }
        }
        let room = self.pool.saturating_sub(self.others_starting(active));
        let mut taken = 0;
        for k in pending.iter().filter(|k| k.tab != active) {
            if taken >= room {
                break;
            }
            if !go.contains(k) {
                go.push(k.clone());
                taken += 1;
            }
        }
        for k in &go {
            self.inflight.retain(|(x, _)| x != k);
            self.inflight.push((k.clone(), now));
        }
        go
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(tab: &str, n: u32) -> Vec<PaneKey> {
        (0..n).map(|i| PaneKey::new(tab, i)).collect()
    }
    fn all(a: &[PaneKey], b: &[PaneKey], c: &[PaneKey]) -> Vec<PaneKey> {
        a.iter().chain(b).chain(c).cloned().collect()
    }
    fn yes(_: &PaneKey) -> bool {
        true
    }

    #[test]
    fn activa_primero_y_el_resto_con_pool_de_4() {
        // AC1: 10 paneles en 3 pestañas (4 + 3 + 3), activa = A.
        let (a, b, c) = (keys("A", 4), keys("B", 3), keys("C", 3));
        let mut q = StartQueue::new(4);
        let t0 = Instant::now();
        let go = q.pump("A", &all(&a, &b, &c), yes, t0);
        assert_eq!(go[..4], a[..], "los de la activa van primero y todos");
        assert_eq!(go.len(), 8, "activa + 4 de las otras");
        assert_eq!(
            go[4..],
            [b[0].clone(), b[1].clone(), b[2].clone(), c[0].clone()]
        );
        assert_eq!(q.others_starting("A"), 4);
        // Nada más hasta que salga alguno.
        let pend: Vec<_> = c[1..].to_vec();
        assert!(q.pump("A", &pend, yes, t0).is_empty());
        // Un primer byte libera una plaza -> arranca exactamente uno más.
        q.done(&b[0]);
        let go = q.pump("A", &pend, yes, t0);
        assert_eq!(go, vec![c[1].clone()]);
        assert!(q.others_starting("A") <= 4);
    }

    #[test]
    fn nunca_mas_de_pool_de_otras_en_vuelo() {
        let (a, b, c) = (keys("A", 2), keys("B", 5), keys("C", 5));
        let mut pend = all(&a, &b, &c);
        let mut q = StartQueue::new(4);
        let t0 = Instant::now();
        let mut order = Vec::new();
        for _ in 0..20 {
            let go = q.pump("A", &pend, yes, t0);
            assert!(q.others_starting("A") <= 4);
            pend.retain(|k| !go.contains(k));
            order.extend(go.clone());
            // el primero de las otras en vuelo emite su primer byte
            if let Some((k, _)) = q.inflight.iter().find(|(k, _)| k.tab != "A").cloned() {
                q.done(&k);
            }
        }
        assert!(pend.is_empty(), "todos acaban arrancando: {pend:?}");
        assert_eq!(order.len(), 12);
        assert_eq!(order[..2], a[..], "la activa antes que nadie");
    }

    #[test]
    fn sin_bytes_sale_del_pool_a_los_3_s() {
        let b = keys("B", 6);
        let mut q = StartQueue::new(4);
        let t0 = Instant::now();
        assert_eq!(q.pump("A", &b, yes, t0).len(), 4);
        assert_eq!(q.next_deadline(), Some(t0 + START_TIMEOUT));
        let pend = &b[4..];
        assert!(q
            .pump("A", pend, yes, t0 + Duration::from_millis(2999))
            .is_empty());
        let go = q.pump("A", pend, yes, t0 + START_TIMEOUT);
        assert_eq!(go, pend, "caducadas las 4, entran las 2 restantes");
    }

    #[test]
    fn cambio_de_pestana_activa_promueve_sus_paneles() {
        let (a, b, c) = (keys("A", 1), keys("B", 1), keys("C", 6));
        let mut q = StartQueue::new(4);
        let t0 = Instant::now();
        let go = q.pump("A", &all(&a, &b, &c), yes, t0);
        assert_eq!(go.len(), 5); // A + B0 + C0..C2
                                 // el usuario pasa a C: sus 3 paneles restantes arrancan YA aunque el pool de otras esté lleno
        let pend = c[3..].to_vec();
        assert_eq!(q.pump("C", &pend, yes, t0), pend);
        // la pestaña recién activa va al frente aunque el llamador la liste después
        let pend = vec![PaneKey::new("D", 0), PaneKey::new("B", 9)];
        let go = q.pump("B", &pend, yes, t0);
        assert_eq!(go[0], PaneKey::new("B", 9));
    }

    #[test]
    fn cierre_de_pestana_con_paneles_en_cola_los_saca() {
        let (a, b, c) = (keys("A", 1), keys("B", 6), keys("C", 1));
        let mut q = StartQueue::new(4);
        let t0 = Instant::now();
        q.pump("A", &all(&a, &b, &c), yes, t0);
        // se cierra B: desaparecen del pendiente y de «vivos»; sus plazas se liberan y C arranca
        let pend = vec![c[0].clone()];
        let go = q.pump("A", &pend, |k| k.tab != "B", t0);
        assert_eq!(go, pend);
        assert_eq!(q.others_starting("A"), 1);
    }

    #[test]
    fn un_arranque_fallido_no_bloquea_la_cola() {
        // Fallo (Opened(Err)) = `done` desde la vista; silencio o pánico del arranque = caducidad. En ambos casos avanza.
        let b = keys("B", 6);
        let mut q = StartQueue::new(4);
        let t0 = Instant::now();
        q.pump("A", &b, yes, t0);
        for k in &b[..4] {
            q.done(k); // falló la apertura de los 4
        }
        assert_eq!(q.pump("A", &b[4..], yes, t0).len(), 2);
        // done de un panel desconocido o repetido es inocuo
        q.done(&PaneKey::new("Z", 1));
        q.done(&b[0]);
        // y sin `done` (pánico en el hilo de apertura) la caducidad libera las plazas
        let mut q = StartQueue::new(4);
        q.pump("A", &b, yes, t0);
        assert_eq!(q.pump("A", &b[4..], yes, t0 + START_TIMEOUT).len(), 2);
    }

    #[test]
    fn pool_10_equivale_al_arranque_previo() {
        // AC4: con START_POOL=10 y ≤ 10 paneles, todos arrancan en la primera llamada (como antes de la story).
        let (a, b, c) = (keys("A", 4), keys("B", 3), keys("C", 3));
        let pend = all(&a, &b, &c);
        let mut q = StartQueue::new(10);
        let go = q.pump("A", &pend, yes, Instant::now());
        assert_eq!(go, pend);
        assert!(q.pump("A", &[], yes, Instant::now()).is_empty());
    }

    #[test]
    fn sin_cola_no_hay_plazo_pendiente() {
        let q = StartQueue::new(4);
        assert_eq!(q.next_deadline(), None, "0 temporizadores en reposo");
    }
}
