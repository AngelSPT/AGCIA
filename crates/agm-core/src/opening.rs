//! Estado puro de las aperturas de proyecto en curso (story 94, FR-71, R65). Cada apertura tiene una generación (`gen`)
//! única: un resultado del sondeo con una `gen` que ya no está registrada (pestaña «abriendo…» cerrada, reintento
//! posterior) se descarta. No sabe nada de GPUI ni de WSL, así que las carreras se prueban aquí.

/// En qué punto está una apertura.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpenState {
    /// Sondeo en vuelo: la pestaña muestra «abriendo…».
    Probing,
    /// El sondeo falló (carpeta inexistente, WSL caído, timeout): la pestaña muestra el error con «Reintentar/Cerrar».
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opening {
    pub gen: u64,
    /// Ruta tal como la dio el usuario (para el tooltip, el reintento y `open_folder`).
    pub path: String,
    /// Clave canónica (`folders::key`) para no abrir dos veces la misma carpeta a la vez.
    pub key: String,
    pub state: OpenState,
}

/// Resultado de pedir una apertura.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Begin {
    /// Hay que lanzar un sondeo con esta `gen` (apertura nueva o reintento de una fallida).
    Started(u64),
    /// Ya hay un sondeo en vuelo de esa carpeta: no se lanza otro, solo se enfoca su pestaña.
    Existing(u64),
}

#[derive(Debug, Default)]
pub struct Openings {
    list: Vec<Opening>,
    next: u64,
}

/// Nombre corto de la carpeta para el título de la pestaña.
pub fn label(path: &str) -> String {
    let t = path.trim();
    let p = t.trim_end_matches(['/', '\\']);
    p.rsplit(['/', '\\'])
        .find(|s| !s.is_empty())
        .unwrap_or(t)
        .to_string()
}

impl Openings {
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn len(&self) -> usize {
        self.list.len()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Opening> {
        self.list.iter()
    }

    pub fn get(&self, gen: u64) -> Option<&Opening> {
        self.list.iter().find(|o| o.gen == gen)
    }

    /// Apertura (en cualquier estado) de la carpeta `path`.
    pub fn find(&self, path: &str) -> Option<&Opening> {
        let key = crate::folders::key(path).unwrap_or_else(|| path.trim().to_string());
        self.list.iter().find(|o| o.key == key)
    }

    /// Registra una apertura. Misma carpeta ya sondeándose → `Existing` (sin segundo sondeo); misma carpeta fallida →
    /// se reintenta con `gen` nueva (el resultado tardío del intento anterior ya no vale).
    pub fn begin(&mut self, path: &str) -> Begin {
        let key = crate::folders::key(path).unwrap_or_else(|| path.trim().to_string());
        self.next += 1;
        let gen = self.next;
        if let Some(o) = self.list.iter_mut().find(|o| o.key == key) {
            if o.state == OpenState::Probing {
                return Begin::Existing(o.gen);
            }
            o.gen = gen;
            o.state = OpenState::Probing;
            return Begin::Started(gen);
        }
        self.list.push(Opening {
            gen,
            path: path.to_string(),
            key,
            state: OpenState::Probing,
        });
        Begin::Started(gen)
    }

    /// Llegó un resultado correcto: retira la apertura y la devuelve. `None` = `gen` vieja (se descarta).
    pub fn complete(&mut self, gen: u64) -> Option<Opening> {
        let i = self
            .list
            .iter()
            .position(|o| o.gen == gen && o.state == OpenState::Probing)?;
        Some(self.list.remove(i))
    }

    /// Llegó un fallo: la apertura pasa a `Failed`. `false` = `gen` vieja (se descarta).
    pub fn fail(&mut self, gen: u64, msg: String) -> bool {
        match self
            .list
            .iter_mut()
            .find(|o| o.gen == gen && o.state == OpenState::Probing)
        {
            Some(o) => {
                o.state = OpenState::Failed(msg);
                true
            }
            None => false,
        }
    }

    /// Cierra la pestaña «abriendo…»/fallida: el resultado que llegue después se descarta.
    pub fn cancel(&mut self, gen: u64) -> Option<Opening> {
        let i = self.list.iter().position(|o| o.gen == gen)?;
        Some(self.list.remove(i))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn g(b: Begin) -> u64 {
        match b {
            Begin::Started(g) | Begin::Existing(g) => g,
        }
    }

    #[test]
    fn apertura_normal_se_completa_una_vez() {
        let mut o = Openings::default();
        let a = g(o.begin("/home/u/p"));
        assert_eq!(o.get(a).unwrap().state, OpenState::Probing);
        assert_eq!(o.complete(a).unwrap().path, "/home/u/p");
        assert!(o.is_empty());
        assert!(o.complete(a).is_none(), "un segundo resultado se descarta");
    }

    #[test]
    fn cerrar_mientras_abre_descarta_el_resultado() {
        let mut o = Openings::default();
        let a = g(o.begin("/home/u/p"));
        assert!(o.cancel(a).is_some());
        assert!(o.complete(a).is_none());
        assert!(!o.fail(a, "x".into()));
        assert!(o.is_empty());
    }

    #[test]
    fn abrir_dos_veces_la_misma_carpeta_no_duplica() {
        let mut o = Openings::default();
        let a = g(o.begin("C:\\Users\\x\\Proy"));
        assert_eq!(o.begin("c:\\users\\x\\proy"), Begin::Existing(a));
        assert_eq!(o.len(), 1);
        // en Linux se distingue mayúsculas
        assert!(matches!(o.begin("/home/u/A"), Begin::Started(_)));
        assert!(matches!(o.begin("/home/u/a"), Begin::Started(_)));
        assert_eq!(o.len(), 3);
    }

    #[test]
    fn abrir_varias_a_la_vez_y_resultados_fuera_de_orden() {
        let mut o = Openings::default();
        let (a, b, c) = (g(o.begin("/a")), g(o.begin("/b")), g(o.begin("/c")));
        assert_eq!(o.complete(c).unwrap().path, "/c");
        assert!(o.fail(a, "WSL caído".into()));
        assert_eq!(o.complete(b).unwrap().path, "/b");
        assert_eq!(o.len(), 1);
        assert!(matches!(o.get(a).unwrap().state, OpenState::Failed(_)));
    }

    #[test]
    fn reintento_tras_fallo_invalida_el_resultado_del_intento_anterior() {
        let mut o = Openings::default();
        let a = g(o.begin("/x"));
        assert!(o.fail(a, "timeout".into()));
        assert!(o.complete(a).is_none(), "una fallida no se completa");
        let b = match o.begin("/x") {
            Begin::Started(b) => b,
            other => panic!("{other:?}"),
        };
        assert_ne!(a, b);
        assert!(
            o.complete(a).is_none(),
            "resultado tardío del intento viejo"
        );
        assert!(o.complete(b).is_some());
    }

    #[test]
    fn un_fallo_tardio_no_pisa_una_apertura_ya_completada() {
        let mut o = Openings::default();
        let a = g(o.begin("/x"));
        assert!(o.complete(a).is_some());
        assert!(!o.fail(a, "tarde".into()));
    }

    #[test]
    fn find_y_label() {
        let mut o = Openings::default();
        o.begin("/home/u/mi proyecto/");
        assert!(o.find("/home/u/mi proyecto/").is_some());
        assert!(o.find("/otra").is_none());
        assert_eq!(label("/home/u/mi proyecto/"), "mi proyecto");
        assert_eq!(label("C:\\Users\\x\\Proy"), "Proy");
        assert_eq!(label("/"), "/");
    }
}
