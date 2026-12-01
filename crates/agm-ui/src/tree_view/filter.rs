//! Filtro del árbol (story 114, FR-89 b): preferencias globales («Ocultar ignorados» y patrones ocultos, que son las de
//! `config.toml`) y teclado del filtro por nombre. El predicado y la evaluación viven en `agm_core::treefilter` (puros);
//! aquí solo hay estado compartido entre todas las pestañas y la clasificación de teclas (con test de colisiones).
//!
//! Compartido = un `static` con generación: cada `TreeView` compara la generación al pintar y, si cambió, reaplica el filtro a
//! su modelo (y avisa al hilo del árbol de «mostrar ignorados»). Así un cambio desde Ajustes, desde el ojo de la cabecera o
//! desde `config.toml` llega a todas las pestañas sin recorrerlas ni mantener suscripciones.
use agm_core::treefilter::{PatternSet, TreeFilter};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, RwLock};

static HIDE_IGNORED: AtomicBool = AtomicBool::new(true);
static GEN: AtomicU64 = AtomicU64::new(1);

/// Patrones ocultos: los globales (`hidden_patterns`) y, por proyecto (story 124), los de `[projects."<ruta>"]`. De cada
/// proyecto se guarda ya el conjunto COMBINADO (globales + suyos) compilado una sola vez, no por pulsación del filtro.
#[derive(Default)]
struct Patterns {
    global: Arc<PatternSet>,
    /// Lista propia de cada proyecto (clave = `settings::project_fold`).
    own: HashMap<String, Vec<String>>,
    combined: HashMap<String, Arc<PatternSet>>,
}

impl Patterns {
    fn rebuild(&mut self) {
        let g = self.global.raw().to_vec();
        self.combined = self
            .own
            .iter()
            .map(|(k, own)| {
                let mut all = g.clone();
                all.extend(own.iter().filter(|p| !g.contains(p)).cloned());
                (k.clone(), Arc::new(PatternSet::new(&all)))
            })
            .collect();
    }
}

static PATTERNS: RwLock<Option<Patterns>> = RwLock::new(None);

/// «Ocultar ignorados» (por defecto sí).
pub fn hide_ignored() -> bool {
    HIDE_IGNORED.load(Ordering::Relaxed)
}

/// Fija «Ocultar ignorados». Devuelve si cambió (y entonces sube la generación).
pub fn set_hide_ignored(on: bool) -> bool {
    if HIDE_IGNORED.swap(on, Ordering::Relaxed) == on {
        return false;
    }
    GEN.fetch_add(1, Ordering::Relaxed);
    true
}

/// Patrones ocultos efectivos del proyecto `project` (clave de `settings::project_fold`): globales + los del proyecto.
pub fn patterns_for(project: &str) -> Arc<PatternSet> {
    let g = PATTERNS.read().unwrap_or_else(|e| e.into_inner());
    match g.as_ref() {
        None => Arc::default(),
        Some(p) => p
            .combined
            .get(project)
            .cloned()
            .unwrap_or_else(|| p.global.clone()),
    }
}

/// Solo los patrones globales.
#[cfg(test)]
pub fn patterns() -> Arc<PatternSet> {
    PATTERNS
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map(|p| p.global.clone())
        .unwrap_or_default()
}

/// Lista propia de patrones del proyecto (sin los globales); vacía si no tiene.
#[cfg(test)]
pub fn project_patterns(project: &str) -> Vec<String> {
    PATTERNS
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(|p| p.own.get(project).cloned())
        .unwrap_or_default()
}

/// Fija los patrones ocultos globales (los inválidos se descartan). Devuelve si cambió la lista.
pub fn set_patterns(list: &[String]) -> bool {
    let new = Arc::new(PatternSet::new(list));
    let mut g = PATTERNS.write().unwrap_or_else(|e| e.into_inner());
    let p = g.get_or_insert_with(Patterns::default);
    if p.global.raw() == new.raw() {
        return false;
    }
    p.global = new;
    p.rebuild();
    GEN.fetch_add(1, Ordering::Relaxed);
    true
}

/// Story 124: fija los patrones propios del proyecto `project` (los inválidos se descartan; vacío = quitarlos). Devuelve si
/// cambiaron. Solo las vistas de ese proyecto verán otro filtro (las demás recalculan el mismo y no relistan).
pub fn set_project_patterns(project: &str, list: &[String]) -> bool {
    let clean: Vec<String> = PatternSet::new(list).raw().to_vec();
    let mut g = PATTERNS.write().unwrap_or_else(|e| e.into_inner());
    let p = g.get_or_insert_with(Patterns::default);
    let same = p.own.get(project).map_or(clean.is_empty(), |o| *o == clean);
    if same {
        return false;
    }
    if clean.is_empty() {
        p.own.remove(project);
    } else {
        p.own.insert(project.to_string(), clean);
    }
    p.rebuild();
    GEN.fetch_add(1, Ordering::Relaxed);
    true
}

/// Valores de `config.toml` al arrancar (`None` = ausente: ocultar ignorados, sin patrones).
pub fn init(
    hide: Option<bool>,
    patterns: Option<&[String]>,
    projects: &std::collections::BTreeMap<String, Vec<String>>,
) {
    set_hide_ignored(hide.unwrap_or(true));
    set_patterns(patterns.unwrap_or(&[]));
    for (k, l) in projects {
        set_project_patterns(k, l);
    }
}

/// Generación de las preferencias (sube con cada cambio efectivo).
pub fn generation() -> u64 {
    GEN.load(Ordering::Relaxed)
}

/// El filtro efectivo: preferencias globales + patrones del proyecto + el texto de esta vista.
pub fn current(query: &str, project: &str) -> TreeFilter {
    TreeFilter::new(query, hide_ignored(), patterns_for(project))
}

/// Qué hace una tecla con el filtro.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterKey {
    /// Borra el último carácter (solo con el filtro abierto).
    Backspace,
    /// Cierra el filtro (Esc con el filtro abierto).
    Close,
    /// No es del filtro: sigue el manejo normal del árbol.
    None,
}

/// Clasifica una tecla de edición del filtro (el TEXTO llega por `EntityInputHandler`, no por aquí: teclas muertas, AltGr e
/// IME sin duplicados). Con el filtro cerrado ninguna tecla es suya.
pub fn key_action(
    key: &str,
    ctrl: bool,
    shift: bool,
    alt: bool,
    platform: bool,
    open: bool,
) -> FilterKey {
    if !open || ctrl || alt || platform {
        return FilterKey::None;
    }
    match (key, shift) {
        ("escape", false) => FilterKey::Close,
        ("backspace", _) => FilterKey::Backspace,
        _ => FilterKey::None,
    }
}

/// Texto que el filtro acepta de `s`: sin controles; con el filtro cerrado, sin espacios al principio (una barra espaciadora
/// suelta no abre un filtro vacío). `None` si no queda nada.
pub fn accept_text(s: &str, open: bool) -> Option<String> {
    let clean: String = s.chars().filter(|c| !c.is_control()).collect();
    let clean = if open {
        clean
    } else {
        clean.trim_start().to_string()
    };
    (!clean.is_empty()).then_some(clean)
}

#[cfg(test)]
mod tests {
    use super::*;
    use agm_core::shortcuts::{canonical, Scope, SHORTCUTS};

    /// Los tests que tocan las preferencias globales no pueden correr a la vez.
    static GLOBAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn solo_esc_y_retroceso_con_el_filtro_abierto() {
        assert_eq!(
            key_action("escape", false, false, false, false, true),
            FilterKey::Close
        );
        assert_eq!(
            key_action("backspace", false, false, false, false, true),
            FilterKey::Backspace
        );
        assert_eq!(
            key_action("backspace", false, true, false, false, true),
            FilterKey::Backspace
        );
        // cerrado: nada es del filtro
        assert_eq!(
            key_action("escape", false, false, false, false, false),
            FilterKey::None
        );
        assert_eq!(
            key_action("backspace", false, false, false, false, false),
            FilterKey::None
        );
        // con modificadores, las teclas siguen siendo del árbol (Ctrl+…, Alt+…)
        assert_eq!(
            key_action("backspace", true, false, false, false, true),
            FilterKey::None
        );
        assert_eq!(
            key_action("escape", false, false, true, false, true),
            FilterKey::None
        );
        // las teclas de siempre no son del filtro
        for k in ["f2", "f5", "delete", "enter", "up", "down", "left", "right"] {
            assert_eq!(
                key_action(k, false, false, false, false, true),
                FilterKey::None,
                "{k}"
            );
        }
    }

    #[test]
    fn texto_aceptado() {
        assert_eq!(accept_text("a", false).as_deref(), Some("a"));
        assert_eq!(
            accept_text(" ", false),
            None,
            "el espacio no abre el filtro"
        );
        assert_eq!(accept_text(" a", false).as_deref(), Some("a"));
        assert_eq!(accept_text(" ", true).as_deref(), Some(" "));
        assert_eq!(
            accept_text("\u{3}", true),
            None,
            "los controles (Ctrl+C) no son texto"
        );
        assert_eq!(accept_text("ñ", false).as_deref(), Some("ñ"));
    }

    /// Colisiones (story 114, riesgo 2): el filtro se abre con texto imprimible SIN modificadores. Ningún atajo del registro
    /// con ámbito de árbol o global es una letra, un dígito o un signo suelto, así que escribir no puede disparar nada más.
    #[test]
    fn ningun_atajo_del_arbol_o_global_es_una_tecla_de_texto_suelta() {
        for s in SHORTCUTS
            .iter()
            .filter(|s| s.scope.overlaps(Scope::Tree) && s.id != "tree.filter")
        {
            for chord in canonical(s.keys) {
                let bare_text = !chord.contains('+')
                    && chord.chars().count() == 1
                    && chord
                        .chars()
                        .all(|c| c.is_alphanumeric() || c.is_ascii_punctuation());
                // Una única tecla imprimible sin modificadores colisionaría con el filtro.
                assert!(
                    !bare_text,
                    "`{}` ({}) es texto suelto en el árbol",
                    s.keys, s.id
                );
            }
        }
    }

    #[test]
    fn preferencias_globales_con_generacion() {
        let _g = GLOBAL.lock().unwrap_or_else(|e| e.into_inner());
        // El estado es global (otros tests del crate no lo tocan): se restaura al final.
        let (h0, p0) = (hide_ignored(), patterns().raw().to_vec());
        let g0 = generation();
        assert!(set_hide_ignored(!h0));
        assert!(!set_hide_ignored(!h0), "sin cambio no sube la generación");
        assert!(set_patterns(&["*.log".into(), "{roto".into()]));
        assert_eq!(patterns().raw(), ["*.log"]);
        assert!(!set_patterns(&["*.log".into()]));
        assert!(generation() >= g0 + 2);
        assert!(current("ab", "x").has_query());
        set_hide_ignored(h0);
        set_patterns(&p0);
    }

    #[test]
    fn patrones_por_proyecto_se_combinan_con_los_globales() {
        let _g = GLOBAL.lock().unwrap_or_else(|e| e.into_inner());
        let p0 = patterns().raw().to_vec();
        set_patterns(&["*.tmp".into()]);
        assert!(set_project_patterns(
            "/t124/a",
            &["*.log".into(), "{roto".into()]
        ));
        assert!(!set_project_patterns("/t124/a", &["*.log".into()]));
        let a = patterns_for("/t124/a");
        assert!(a.hides("x.log", "x.log", false) && a.hides("x.tmp", "x.tmp", false));
        let b = patterns_for("/t124/b");
        assert!(!b.hides("x.log", "x.log", false) && b.hides("x.tmp", "x.tmp", false));
        assert_eq!(project_patterns("/t124/a"), ["*.log"]);
        // cambiar los globales rehace la combinación de los proyectos
        set_patterns(&["*.bak".into()]);
        let a = patterns_for("/t124/a");
        assert!(a.hides("x.bak", "x.bak", false) && !a.hides("x.tmp", "x.tmp", false));
        assert!(set_project_patterns("/t124/a", &[]));
        assert!(!patterns_for("/t124/a").hides("x.log", "x.log", false));
        set_patterns(&p0);
    }
}
