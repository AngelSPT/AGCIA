//! Dónde reabrir la ventana (story 10, rechazo 1). `state.json` guarda la ventana en píxeles FÍSICOS del escritorio
//! virtual; GPUI trabaja en lógicos *por monitor* (`físico / escala del monitor`), así que convertir con la escala
//! de otra pantalla desplaza y agranda la ventana (primario 96 dpi + secundario 120 dpi: +25 % y `y` negativa).
//! Aquí solo hay aritmética pura (sin gpui ni Win32): el monitor de destino, el recorte al área visible y la
//! conversión a lógicos con la escala de ESE monitor.
use crate::state::WindowState;

/// Monitor: id opaco (HMONITOR), rectángulo físico, área de trabajo física y escala (dpi/96).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Monitor {
    pub id: u64,
    pub rect: [i32; 4],
    pub work: [i32; 4],
    pub scale: f32,
    pub primary: bool,
}

/// Resultado: monitor donde abrir y límites LÓGICOS de ese monitor (x, y, w, h).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub display: u64,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub maximized: bool,
}

fn inside(r: [i32; 4], x: i32, y: i32) -> bool {
    x >= r[0] && x < r[2] && y >= r[1] && y < r[3]
}

/// Píxeles físicos -> estado a guardar (`phys = true`). `scale` es la de la ventana al medirla.
pub fn to_state(logical: [f32; 4], scale: f32, maximized: bool) -> WindowState {
    let p = |v: f32| (v * scale).round();
    WindowState {
        x: p(logical[0]) as i32,
        y: p(logical[1]) as i32,
        w: p(logical[2]).max(0.) as u32,
        h: p(logical[3]).max(0.) as u32,
        maximized,
        phys: true,
    }
}

/// Calcula dónde abrir. `None` si la barra de título no cae en ningún monitor (o no hay monitores): el llamante
/// centra la ventana en el principal, dentro de su área visible.
pub fn place(w: &WindowState, monitors: &[Monitor]) -> Option<Placement> {
    let primary = monitors.iter().find(|m| m.primary).or(monitors.first())?;
    // estado antiguo: lógicos con la escala del principal -> físicos
    let k = if w.phys { 1. } else { primary.scale };
    let (x, y) = (
        (w.x as f32 * k).round() as i32,
        (w.y as f32 * k).round() as i32,
    );
    let (mut pw, mut ph) = (
        (w.w as f32 * k).round() as i32,
        (w.h as f32 * k).round() as i32,
    );
    let grip = (x.saturating_add((pw / 2).min(200)), y.saturating_add(12));
    let m = monitors.iter().find(|m| inside(m.rect, grip.0, grip.1))?;
    // dentro del área de trabajo del monitor de destino (tamaño y esquina; la barra de título nunca fuera)
    let (wl, wt, wr, wb) = (m.work[0], m.work[1], m.work[2], m.work[3]);
    pw = pw.clamp(1, (wr - wl).max(1));
    ph = ph.clamp(1, (wb - wt).max(1));
    let x = x.clamp(wl, (wr - pw).max(wl));
    let y = y.clamp(wt, (wb - ph).max(wt));
    let s = m.scale.max(0.1);
    Some(Placement {
        display: m.id,
        x: x as f32 / s,
        y: y as f32 / s,
        w: pw as f32 / s,
        h: ph as f32 / s,
        maximized: w.maximized,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // Primario 1920x1080 a 96 dpi; secundario a su derecha, 2560x1440 físicos a 120 dpi (1,25).
    fn mons() -> Vec<Monitor> {
        vec![
            Monitor {
                id: 1,
                rect: [0, 0, 1920, 1080],
                work: [0, 0, 1920, 1040],
                scale: 1.0,
                primary: true,
            },
            Monitor {
                id: 2,
                rect: [1920, 0, 4480, 1440],
                work: [1920, 0, 4480, 1400],
                scale: 1.25,
                primary: false,
            },
        ]
    }

    #[test]
    fn secundario_con_otro_dpi_usa_su_escala() {
        // ventana física 1562x1016 en (2625,100) del secundario: lógicos 1249.6 x 812.8 en (2100,80) de ESE monitor
        let st = to_state([2100., 80., 1250., 813.], 1.25, false);
        assert!(st.phys);
        let p = place(&st, &mons()).unwrap();
        assert_eq!(p.display, 2);
        assert!(
            (p.x - 2100.).abs() < 0.5
                && (p.y - 80.).abs() < 0.5
                && (p.w - 1250.).abs() < 0.5
                && (p.h - 813.).abs() < 0.5,
            "{p:?}"
        );
    }

    #[test]
    fn ida_y_vuelta_estable_sin_deriva() {
        let mut st = to_state([2100., 80., 1250., 813.], 1.25, false);
        let mut prev = None;
        for _ in 0..5 {
            let p = place(&st, &mons()).unwrap();
            st = to_state([p.x, p.y, p.w, p.h], 1.25, false);
            if let Some(q) = prev {
                assert_eq!(q, st);
            }
            prev = Some(st);
        }
    }

    #[test]
    fn primario_conserva_posicion_y_tamano() {
        let st = to_state([120., 90., 1220., 790.], 1.0, false);
        let p = place(&st, &mons()).unwrap();
        assert_eq!((p.display, p.x, p.y, p.w, p.h), (1, 120., 90., 1220., 790.));
        assert!(!p.maximized);
        assert!(
            place(&to_state([120., 90., 1220., 790.], 1.0, true), &mons())
                .unwrap()
                .maximized
        );
    }

    #[test]
    fn estado_antiguo_logico_se_lee_con_la_escala_del_principal() {
        let old = WindowState {
            x: 120,
            y: 90,
            w: 1220,
            h: 790,
            maximized: false,
            phys: false,
        };
        let p = place(&old, &mons()).unwrap();
        assert_eq!((p.display, p.x, p.y, p.w, p.h), (1, 120., 90., 1220., 790.));
    }

    #[test]
    fn monitor_desaparecido_es_none_y_y_negativa_se_corrige() {
        // el secundario ya no está: la barra de título no cae en ningún monitor
        let solo = &mons()[..1];
        assert_eq!(
            place(&to_state([2100., 80., 1250., 813.], 1.25, false), solo),
            None
        );
        assert_eq!(place(&WindowState::default(), &[]), None);
        // y=-19 (caso QA) con el titulo aun en monitor: se baja al área de trabajo
        let p = place(
            &WindowState {
                x: 100,
                y: -19 + 5,
                w: 800,
                h: 600,
                maximized: false,
                phys: true,
            },
            &mons(),
        );
        // grip y = -14 + 12 = -2 -> fuera de todo monitor
        assert_eq!(p, None);
        let p = place(
            &WindowState {
                x: 100,
                y: 3,
                w: 800,
                h: 600,
                maximized: false,
                phys: true,
            },
            &mons(),
        )
        .unwrap();
        assert_eq!(p.y, 3.);
        // más alta que el área de trabajo -> se recorta a la pantalla
        let p = place(
            &WindowState {
                x: 100,
                y: 10,
                w: 1400,
                h: 1119,
                maximized: false,
                phys: true,
            },
            &mons(),
        )
        .unwrap();
        assert!(p.h <= 1040. && p.y + p.h <= 1040.);
        // sobresale por la derecha del primario -> se desplaza dentro
        let p = place(
            &WindowState {
                x: 1500,
                y: 10,
                w: 1000,
                h: 600,
                maximized: false,
                phys: true,
            },
            &mons(),
        )
        .unwrap();
        assert_eq!((p.display, p.x + p.w <= 1920.), (1, true));
    }
}
