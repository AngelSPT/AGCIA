//! Barra de desplazamiento estilo VS Code: geometría pura y política de fundido (story 69, FR-51, architecture §11.1,
//! S150–S152, S148).
//!
//! Todo en unidades libres (px lógicos o líneas): `Metrics{content, viewport, offset}` describe lo desplazable y `track`
//! es el largo del canal donde se pinta el pulgar. `thumb` devuelve `None` si el contenido cabe (sin barra ni hueco).
//! El pegamento con GPUI (`agm-ui::scrollbar`) solo convierte píxeles y reparte eventos.
//!
//! El fundido ([`Fade`]) recibe el `Instant` desde fuera (tests con reloj inyectado): `Full` con hover, desplazamiento o
//! arrastre; vuelve a `Dim` tras `delay` sin actividad. Un único disparo coalescido (`arm`/`fire`, patrón
//! `arm_mode_probe`): nunca hay temporizadores periódicos ni más de una espera viva.
use std::time::{Duration, Instant};

/// Qué se desplaza: largo total, largo visible y desplazamiento actual (0 = arriba).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Metrics {
    pub content: f32,
    pub viewport: f32,
    pub offset: f32,
}

impl Metrics {
    /// Desplazamiento máximo (0 si cabe).
    pub fn max_offset(&self) -> f32 {
        (self.content - self.viewport).max(0.0)
    }

    /// ¿Hay algo que desplazar? Valores no finitos o vista vacía = no.
    pub fn overflows(&self) -> bool {
        self.content.is_finite()
            && self.viewport.is_finite()
            && self.offset.is_finite()
            && self.viewport > 0.0
            && self.content > self.viewport
    }
}

/// Pulgar dentro del canal: inicio y largo, en las unidades de `track`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Thumb {
    pub start: f32,
    pub len: f32,
}

impl Thumb {
    pub fn end(&self) -> f32 {
        self.start + self.len
    }
    pub fn contains(&self, p: f32) -> bool {
        p >= self.start && p <= self.end()
    }
}

/// Desplazamiento acotado a `0..=max_offset` (no finito ⇒ 0).
pub fn clamp(m: &Metrics, offset: f32) -> f32 {
    if !offset.is_finite() {
        return 0.0;
    }
    offset.clamp(0.0, m.max_offset())
}

/// Largo del pulgar: proporcional a `viewport / content`, nunca menor que `min_thumb` ni mayor que el canal.
fn thumb_len(m: &Metrics, track: f32, min_thumb: f32) -> f32 {
    (track * m.viewport / m.content).max(min_thumb).min(track)
}

/// Pulgar para estas métricas en un canal de largo `track`; `None` si el contenido cabe o el canal no tiene sitio.
pub fn thumb(m: &Metrics, track: f32, min_thumb: f32) -> Option<Thumb> {
    if !(m.overflows() && track.is_finite() && track > 0.0) {
        return None;
    }
    let len = thumb_len(m, track, min_thumb);
    let free = track - len;
    let frac = clamp(m, m.offset) / m.max_offset();
    Some(Thumb {
        start: free * frac,
        len,
    })
}

/// Desplazamiento que deja el inicio del pulgar en `thumb_start` (inversa de [`thumb`], acotada).
pub fn offset_for_thumb(m: &Metrics, track: f32, min_thumb: f32, thumb_start: f32) -> f32 {
    if !(m.overflows() && track.is_finite() && track > 0.0) {
        return 0.0;
    }
    let free = track - thumb_len(m, track, min_thumb);
    if free <= 0.0 || !thumb_start.is_finite() {
        return clamp(m, m.offset);
    }
    clamp(m, thumb_start.clamp(0.0, free) / free * m.max_offset())
}

/// Clic en el canal en `click`: pagina (un `viewport`) hacia el punto, sin pasarse de él (el pulgar no salta más allá
/// del clic). Sobre el pulgar no cambia nada.
pub fn page_toward(m: &Metrics, track: f32, min_thumb: f32, click: f32) -> f32 {
    let Some(t) = thumb(m, track, min_thumb) else {
        return 0.0;
    };
    let cur = clamp(m, m.offset);
    // Desplazamiento que centraría el pulgar en el clic: tope del paso (no se cruza el punto pulsado).
    let target = offset_for_thumb(m, track, min_thumb, click - t.len / 2.0);
    if click < t.start {
        clamp(m, (cur - m.viewport).max(target))
    } else if click > t.end() {
        clamp(m, (cur + m.viewport).min(target))
    } else {
        cur
    }
}

/// Mayús+clic en el canal: salta para que el pulgar quede centrado en el punto.
pub fn jump_to(m: &Metrics, track: f32, min_thumb: f32, click: f32) -> f32 {
    let Some(t) = thumb(m, track, min_thumb) else {
        return 0.0;
    };
    offset_for_thumb(m, track, min_thumb, click - t.len / 2.0)
}

/// Visibilidad de la barra.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Vis {
    /// Sin desbordamiento: no se pinta nada (ni hueco).
    Hidden,
    /// Reposo: tenue.
    Dim,
    /// Hover, desplazamiento o arrastre (y hasta `delay` después).
    Full,
}

/// Política de fundido con reloj inyectado (S148). Sin estado de UI: la capa GPUI llama a `poke`/`set_hover`/`set_drag`
/// ante cada evento, pide `arm` para saber si debe lanzar LA espera y, al despertar, `fire` le dice si esperar más o
/// si ya toca atenuar.
#[derive(Debug, Clone)]
pub struct Fade {
    delay: Duration,
    /// Última actividad (desplazamiento, salida del hover, fin de arrastre); `None` = en reposo.
    last: Option<Instant>,
    hover: bool,
    drag: bool,
    /// Hay una espera viva (un solo disparo a la vez).
    armed: bool,
}

impl Fade {
    pub fn new(delay: Duration) -> Self {
        Fade {
            delay,
            last: None,
            hover: false,
            drag: false,
            armed: false,
        }
    }

    /// Visibilidad en `now` (con `overflow` = ¿hay algo que desplazar?).
    pub fn vis(&self, now: Instant, overflow: bool) -> Vis {
        if !overflow {
            Vis::Hidden
        } else if self.hover
            || self.drag
            || self
                .last
                .is_some_and(|t| now.saturating_duration_since(t) < self.delay)
        {
            Vis::Full
        } else {
            Vis::Dim
        }
    }

    /// Desplazamiento (rueda, teclado, revelar, arrastre): plena hasta `delay` después.
    pub fn poke(&mut self, now: Instant) {
        self.last = Some(now);
    }

    /// Entrada/salida del ratón en la vista. Al salir empieza la cuenta del retardo.
    pub fn set_hover(&mut self, on: bool, now: Instant) {
        if self.hover != on {
            self.hover = on;
            self.last = Some(now);
        }
    }

    pub fn hover(&self) -> bool {
        self.hover
    }

    /// Inicio/fin del arrastre del pulgar.
    pub fn set_drag(&mut self, on: bool, now: Instant) {
        if self.drag != on {
            self.drag = on;
            self.last = Some(now);
        }
    }

    pub fn dragging(&self) -> bool {
        self.drag
    }

    /// Cuánto falta para atenuar; `None` si no hay nada pendiente (ya tenue) o si hover/arrastre la sostienen (al
    /// terminar estos se vuelve a pedir).
    pub fn remaining(&self, now: Instant) -> Option<Duration> {
        if self.hover || self.drag {
            return None;
        }
        let t = self.last?;
        let el = now.saturating_duration_since(t);
        (el < self.delay).then(|| self.delay - el)
    }

    /// ¿Hay que lanzar una espera? Verdadero solo si hace falta y no hay otra viva (disparo único coalescido).
    pub fn arm(&mut self, now: Instant) -> Option<Duration> {
        if self.armed {
            return None;
        }
        let d = self.remaining(now)?;
        self.armed = true;
        Some(d)
    }

    /// La espera despertó: `Some(d)` = esperar `d` más (hubo actividad entretanto); `None` = se acabó (la espera muere
    /// y la vista repinta en `Dim` si nada la sostiene).
    pub fn fire(&mut self, now: Instant) -> Option<Duration> {
        let r = self.remaining(now);
        if r.is_none() {
            self.armed = false;
            // Ya pasó el retardo: se olvida la marca (el estado de reposo no guarda nada).
            if !self.hover && !self.drag {
                self.last = None;
            }
        }
        r
    }

    pub fn armed(&self) -> bool {
        self.armed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(content: f32, viewport: f32, offset: f32) -> Metrics {
        Metrics {
            content,
            viewport,
            offset,
        }
    }

    #[test]
    fn sin_desbordamiento_no_hay_pulgar() {
        assert_eq!(thumb(&m(100.0, 100.0, 0.0), 100.0, 24.0), None);
        assert_eq!(thumb(&m(50.0, 100.0, 0.0), 100.0, 24.0), None);
        assert_eq!(thumb(&m(0.0, 0.0, 0.0), 100.0, 24.0), None);
        assert_eq!(thumb(&m(f32::NAN, 100.0, 0.0), 100.0, 24.0), None);
        assert_eq!(
            thumb(&m(200.0, 100.0, 0.0), 0.0, 24.0),
            None,
            "canal sin sitio"
        );
    }

    #[test]
    fn tamano_proporcional_y_posicion() {
        // mitad visible -> pulgar de medio canal; arriba, en medio y abajo
        let t = thumb(&m(200.0, 100.0, 0.0), 100.0, 24.0).unwrap();
        assert_eq!(
            t,
            Thumb {
                start: 0.0,
                len: 50.0
            }
        );
        let t = thumb(&m(200.0, 100.0, 50.0), 100.0, 24.0).unwrap();
        assert_eq!(
            t,
            Thumb {
                start: 25.0,
                len: 50.0
            }
        );
        let t = thumb(&m(200.0, 100.0, 100.0), 100.0, 24.0).unwrap();
        assert_eq!(t.end(), 100.0, "al fondo el pulgar toca el final");
        // canal distinto de la vista (con márgenes)
        let t = thumb(&m(1000.0, 250.0, 375.0), 200.0, 10.0).unwrap();
        assert_eq!(t.len, 50.0);
        assert_eq!(t.start, 75.0);
    }

    #[test]
    fn minimo_de_pulgar_y_clamp() {
        // 10 000 filas en 100 px: proporcional serían 1 px -> mínimo 24
        let t = thumb(&m(10_000.0, 100.0, 0.0), 100.0, 24.0).unwrap();
        assert_eq!(t.len, 24.0);
        let t = thumb(&m(10_000.0, 100.0, 9_900.0), 100.0, 24.0).unwrap();
        assert_eq!(t.end(), 100.0);
        // desplazamiento fuera de rango se acota al pintar
        assert_eq!(
            thumb(&m(200.0, 100.0, 1e9), 100.0, 24.0).unwrap().end(),
            100.0
        );
        assert_eq!(
            thumb(&m(200.0, 100.0, -50.0), 100.0, 24.0).unwrap().start,
            0.0
        );
        // mínimo mayor que el canal: ocupa el canal
        assert_eq!(thumb(&m(200.0, 100.0, 0.0), 10.0, 24.0).unwrap().len, 10.0);
        assert_eq!(clamp(&m(200.0, 100.0, 0.0), 150.0), 100.0);
        assert_eq!(clamp(&m(200.0, 100.0, 0.0), -1.0), 0.0);
        assert_eq!(clamp(&m(200.0, 100.0, 0.0), f32::NAN), 0.0);
    }

    #[test]
    fn offset_for_thumb_es_la_inversa_y_recorre_todo() {
        let mm = m(1000.0, 100.0, 0.0);
        let (track, min) = (100.0, 24.0);
        let len = thumb(&mm, track, min).unwrap().len;
        assert_eq!(offset_for_thumb(&mm, track, min, 0.0), 0.0);
        assert_eq!(
            offset_for_thumb(&mm, track, min, track - len),
            900.0,
            "extremo a extremo = todo el contenido"
        );
        assert_eq!(offset_for_thumb(&mm, track, min, 500.0), 900.0, "acotado");
        assert_eq!(offset_for_thumb(&mm, track, min, -500.0), 0.0);
        for off in [0.0, 123.0, 450.0, 899.0, 900.0] {
            let t = thumb(&m(1000.0, 100.0, off), track, min).unwrap();
            let back = offset_for_thumb(&mm, track, min, t.start);
            assert!((back - off).abs() < 1e-3, "{off} -> {back}");
        }
        assert_eq!(
            offset_for_thumb(&m(50.0, 100.0, 0.0), track, min, 10.0),
            0.0,
            "sin desbordamiento"
        );
    }

    #[test]
    fn clic_en_canal_pagina_hacia_el_punto() {
        let (track, min) = (100.0, 10.0);
        // 1000 de contenido, 100 visibles, arriba: pulgar 0..10
        let mm = m(1000.0, 100.0, 0.0);
        assert_eq!(
            page_toward(&mm, track, min, 90.0),
            100.0,
            "un viewport hacia abajo"
        );
        let mm = m(1000.0, 100.0, 500.0);
        let t = thumb(&mm, track, min).unwrap();
        assert_eq!(
            page_toward(&mm, track, min, 0.0),
            400.0,
            "un viewport hacia arriba"
        );
        assert_eq!(
            page_toward(&mm, track, min, t.start + 1.0),
            500.0,
            "sobre el pulgar no pagina"
        );
        // no se pasa del punto: clic justo debajo del pulgar
        let off = page_toward(&mm, track, min, t.end() + 1.0);
        let t2 = thumb(&m(1000.0, 100.0, off), track, min).unwrap();
        assert!(t2.start <= t.end() + 1.0, "el pulgar no cruza el clic");
        assert!(off > 500.0);
        // acotado en los extremos
        assert_eq!(
            page_toward(&m(1000.0, 100.0, 880.0), track, min, 99.0),
            900.0
        );
        assert_eq!(page_toward(&m(1000.0, 100.0, 30.0), track, min, 0.0), 0.0);
        assert_eq!(
            page_toward(&m(50.0, 100.0, 0.0), track, min, 50.0),
            0.0,
            "sin desbordamiento"
        );
    }

    #[test]
    fn mayus_clic_salta_al_punto() {
        let (track, min) = (100.0, 10.0);
        let mm = m(1000.0, 100.0, 0.0);
        let off = jump_to(&mm, track, min, 50.0);
        let t = thumb(&m(1000.0, 100.0, off), track, min).unwrap();
        assert!(
            (t.start + t.len / 2.0 - 50.0).abs() < 1e-3,
            "pulgar centrado en el clic"
        );
        assert_eq!(jump_to(&mm, track, min, 100.0), 900.0);
        assert_eq!(jump_to(&mm, track, min, 0.0), 0.0);
    }

    const D: Duration = Duration::from_millis(1000);

    #[test]
    fn fundido_dim_full_y_vuelta_con_reloj_inyectado() {
        let t0 = Instant::now();
        let mut f = Fade::new(D);
        assert_eq!(
            f.vis(t0, false),
            Vis::Hidden,
            "sin desbordamiento no hay barra"
        );
        assert_eq!(f.vis(t0, true), Vis::Dim, "reposo = tenue");
        assert_eq!(f.remaining(t0), None, "en reposo no hay nada pendiente");
        // desplazar -> plena; tras el retardo, tenue
        f.poke(t0);
        assert_eq!(f.vis(t0, true), Vis::Full);
        assert_eq!(f.vis(t0 + Duration::from_millis(999), true), Vis::Full);
        assert_eq!(f.vis(t0 + D, true), Vis::Dim);
        // hover sostiene la plena sin límite
        let t1 = t0 + Duration::from_secs(5);
        f.set_hover(true, t1);
        assert_eq!(f.vis(t1 + Duration::from_secs(60), true), Vis::Full);
        assert_eq!(f.remaining(t1 + Duration::from_secs(60)), None);
        // al salir empieza la cuenta
        let t2 = t1 + Duration::from_secs(60);
        f.set_hover(false, t2);
        assert_eq!(f.vis(t2, true), Vis::Full);
        assert_eq!(f.remaining(t2), Some(D));
        assert_eq!(f.vis(t2 + D, true), Vis::Dim);
        // arrastre igual que hover
        let t3 = t2 + Duration::from_secs(9);
        f.set_drag(true, t3);
        assert!(f.dragging());
        assert_eq!(f.vis(t3 + Duration::from_secs(30), true), Vis::Full);
        f.set_drag(false, t3 + Duration::from_secs(30));
        assert_eq!(f.vis(t3 + Duration::from_secs(30) + D, true), Vis::Dim);
    }

    #[test]
    fn un_unico_disparo_coalescido() {
        let t0 = Instant::now();
        let mut f = Fade::new(D);
        assert_eq!(f.arm(t0), None, "en reposo no se arma nada");
        f.poke(t0);
        assert_eq!(f.arm(t0), Some(D));
        assert!(f.armed());
        // más actividad mientras espera: NO se arma otra espera
        for i in 1..50 {
            let t = t0 + Duration::from_millis(i * 10);
            f.poke(t);
            assert_eq!(f.arm(t), None, "solo una espera viva");
        }
        let last = t0 + Duration::from_millis(490);
        // despierta a +1 s: hubo actividad, espera lo que falta desde la última
        let w = t0 + D;
        assert_eq!(f.fire(w), Some(last + D - w));
        assert!(f.armed());
        // despierta de nuevo cuando toca: se acaba y queda en reposo sin nada pendiente
        assert_eq!(f.fire(last + D), None);
        assert!(!f.armed());
        assert_eq!(f.vis(last + D, true), Vis::Dim);
        assert_eq!(f.remaining(last + D + Duration::from_secs(3600)), None);
        assert_eq!(
            f.arm(last + D + Duration::from_secs(3600)),
            None,
            "reposo: ni temporizador ni marca"
        );
    }

    #[test]
    fn hover_sostenido_no_arma_y_al_despertar_muere() {
        let t0 = Instant::now();
        let mut f = Fade::new(D);
        f.poke(t0);
        assert!(f.arm(t0).is_some());
        f.set_hover(true, t0 + Duration::from_millis(100));
        // la espera despierta con hover: muere (no hay nada que contar); al salir se vuelve a armar una sola
        assert_eq!(f.fire(t0 + D), None);
        assert!(!f.armed());
        let t1 = t0 + Duration::from_secs(3);
        f.set_hover(false, t1);
        assert_eq!(f.arm(t1), Some(D));
        assert_eq!(f.arm(t1), None);
    }
}
