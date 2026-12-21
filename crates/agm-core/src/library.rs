//! Biblioteca de plantillas de prompt y de layout (story 155, architecture §18.2, FR-106/FR-111, S331–S333). Núcleo sin UI.
//!
//! `<state_dir>/library.json` = `{version, prompts:[{name,text,project?}], layouts:[{name,project?,layout,cmds:{id:cmd}}]}`.
//! Es un archivo aparte de `state.json`. [`Library`] es puro (sin disco ni reloj); [`LibraryStore`] lo persiste con el
//! `write_atomic` de `state.rs` desde un hilo de fondo (patrón de `FolderStore`): un archivo ilegible pasa a `.bad` y se
//! parte de una biblioteca vacía; uno de versión mayor se lee como vacío y NUNCA se escribe.
//! Los nombres son únicos por ámbito (global, o proyecto según [`project_key`]).
use crate::diag::LockOk;
use crate::layout::Layout;
use crate::settings::project_key;
use crate::state::{free_bad_path_for, write_atomic, LayoutState};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

pub const LIBRARY_VERSION: u32 = 1;
pub const FILE: &str = "library.json";
/// Longitud máxima del nombre, en caracteres (S331).
pub const MAX_NAME: usize = 60;
/// Tamaño máximo del texto de una plantilla de prompt, en bytes (S331).
pub const MAX_TEXT: usize = 8 * 1024;
/// Longitud máxima del comando inicial de un panel, en caracteres (S333).
pub const MAX_CMD: usize = 200;
/// Topes defensivos al leer un archivo editado a mano.
const MAX_PROMPTS: usize = 500;
const MAX_LAYOUTS: usize = 200;
/// Tamaño máximo de `library.json` que se lee en memoria (QA 155): más grande = ilegible (`.bad`), nunca se parsea.
pub const MAX_FILE: u64 = 8 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptTpl {
    pub name: String,
    pub text: String,
    /// Clave de proyecto (`project_key`); `None` = global.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayoutTpl {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    pub layout: LayoutState,
    /// Comando inicial por id de panel (solo paneles `bash`).
    #[serde(default)]
    pub cmds: BTreeMap<u32, String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LibError {
    /// Nombre vacío, de más de 60 caracteres o con caracteres de control.
    BadName,
    /// Ya existe una plantilla con ese nombre en el mismo ámbito.
    Duplicate,
    /// No existe la plantilla indicada.
    NotFound,
    /// Texto de más de 8 KiB o con NUL/controles de terminal.
    BadText,
    /// Layout que `Layout::import` rechaza (estructura, profundidad, más de `MAX_PANES`).
    BadLayout,
    /// Comando inicial inválido: > 200 caracteres, con controles, para un panel que no es `bash` o que no existe.
    BadCmd,
    /// La biblioteca es de una versión mayor: solo lectura.
    ReadOnly,
    /// Se alcanzó el tope de plantillas (500 de prompt / 200 de layout); lo que sobrepasa se descartaría al recargar.
    Full,
}

fn valid_name(n: &str) -> bool {
    let c = n.chars().count();
    (1..=MAX_NAME).contains(&c) && !n.chars().any(char::is_control) && !n.trim().is_empty()
}

/// El texto admite saltos de línea y tabuladores (multilínea, FR-106 AC3), pero no NUL ni otros controles de terminal.
fn valid_text(t: &str) -> bool {
    t.len() <= MAX_TEXT
        && !t
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
}

fn valid_cmd(c: &str) -> bool {
    !c.trim().is_empty() && c.chars().count() <= MAX_CMD && !c.chars().any(char::is_control)
}

/// Normaliza el ámbito: vacío = global; si no, la clave canónica del proyecto.
fn scope(project: Option<&str>) -> Option<String> {
    project
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(project_key)
}

/// Valida un layout y sus comandos (S333): estructura por `Layout::import` (incluye `MAX_PANES`), comandos solo en
/// paneles `bash` existentes. Los comandos en blanco se descartan; devuelve el mapa limpio.
pub fn check_layout(
    l: &LayoutState,
    cmds: &BTreeMap<u32, String>,
) -> Result<BTreeMap<u32, String>, LibError> {
    if Layout::import(l).is_none() {
        return Err(LibError::BadLayout);
    }
    let mut out = BTreeMap::new();
    for (id, c) in cmds {
        if c.trim().is_empty() {
            continue;
        }
        let bash = l.panes.iter().any(|p| p.id == *id && p.kind == "bash");
        if !bash || !valid_cmd(c) {
            return Err(LibError::BadCmd);
        }
        out.insert(*id, c.clone());
    }
    Ok(out)
}

/// Una plantilla crea procesos nuevos, incluso si se aplica en el proyecto de origen.
fn template_layout(mut layout: LayoutState) -> LayoutState {
    for pane in &mut layout.panes {
        pane.conversation_id = None;
    }
    layout
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Library {
    pub prompts: Vec<PromptTpl>,
    pub layouts: Vec<LayoutTpl>,
}

/// Resultado de interpretar un `library.json`.
#[derive(Debug, PartialEq)]
pub enum Parsed {
    /// Biblioteca y número de entradas descartadas por inválidas o duplicadas.
    Ok(Library, usize),
    /// `version` mayor que la conocida: se ignora y NO se sobrescribe.
    Newer,
    /// Ilegible.
    Bad,
}

#[derive(Serialize)]
struct OutFile<'a> {
    version: u32,
    prompts: &'a [PromptTpl],
    layouts: &'a [LayoutTpl],
}

impl Library {
    /// Tolerante: cada entrada se valida por separado; las inválidas o duplicadas se descartan y se cuentan.
    pub fn parse(bytes: &[u8]) -> Parsed {
        let Ok(v) = serde_json::from_slice::<serde_json::Value>(bytes) else {
            return Parsed::Bad;
        };
        let Some(obj) = v.as_object() else {
            return Parsed::Bad;
        };
        match obj.get("version").and_then(|x| x.as_u64()) {
            Some(n) if n > LIBRARY_VERSION as u64 => return Parsed::Newer,
            Some(_) => {}
            None => return Parsed::Bad,
        }
        let mut lib = Library::default();
        let mut dropped = 0;
        let list = |k: &str| {
            obj.get(k)
                .and_then(|x| x.as_array())
                .cloned()
                .unwrap_or_default()
        };
        for e in list("prompts") {
            let ok = serde_json::from_value::<PromptTpl>(e)
                .ok()
                .and_then(|mut p| {
                    p.project = scope(p.project.as_deref());
                    (valid_name(&p.name) && valid_text(&p.text)).then_some(p)
                });
            match ok {
                Some(p)
                    if lib.prompts.len() < MAX_PROMPTS
                        && !lib.has_prompt(&p.name, p.project.as_deref()) =>
                {
                    lib.prompts.push(p)
                }
                _ => dropped += 1,
            }
        }
        for e in list("layouts") {
            let ok = serde_json::from_value::<LayoutTpl>(e)
                .ok()
                .and_then(|mut t| {
                    t.project = scope(t.project.as_deref());
                    t.cmds = check_layout(&t.layout, &t.cmds).ok()?;
                    t.layout = template_layout(t.layout);
                    valid_name(&t.name).then_some(t)
                });
            match ok {
                Some(t)
                    if lib.layouts.len() < MAX_LAYOUTS
                        && !lib.has_layout(&t.name, t.project.as_deref()) =>
                {
                    lib.layouts.push(t)
                }
                _ => dropped += 1,
            }
        }
        Parsed::Ok(lib, dropped)
    }

    pub fn to_json(&self) -> Vec<u8> {
        serde_json::to_vec_pretty(&OutFile {
            version: LIBRARY_VERSION,
            prompts: &self.prompts,
            layouts: &self.layouts,
        })
        .unwrap_or_default()
    }

    pub fn has_prompt(&self, name: &str, project: Option<&str>) -> bool {
        self.prompt(name, project).is_some()
    }

    pub fn has_layout(&self, name: &str, project: Option<&str>) -> bool {
        self.layout(name, project).is_some()
    }

    /// Plantillas visibles desde `project`: primero las globales y luego las de ese proyecto, por orden de creación.
    pub fn prompts_for(&self, project: Option<&str>) -> Vec<&PromptTpl> {
        let s = scope(project);
        let mut v: Vec<&PromptTpl> = self
            .prompts
            .iter()
            .filter(|p| p.project.is_none())
            .collect();
        if s.is_some() {
            v.extend(self.prompts.iter().filter(|p| p.project == s));
        }
        v
    }

    pub fn layouts_for(&self, project: Option<&str>) -> Vec<&LayoutTpl> {
        let s = scope(project);
        let mut v: Vec<&LayoutTpl> = self
            .layouts
            .iter()
            .filter(|p| p.project.is_none())
            .collect();
        if s.is_some() {
            v.extend(self.layouts.iter().filter(|p| p.project == s));
        }
        v
    }

    pub fn prompt(&self, name: &str, project: Option<&str>) -> Option<&PromptTpl> {
        let s = scope(project);
        self.prompts
            .iter()
            .find(|p| p.name == name && p.project == s)
    }

    pub fn layout(&self, name: &str, project: Option<&str>) -> Option<&LayoutTpl> {
        let s = scope(project);
        self.layouts
            .iter()
            .find(|p| p.name == name && p.project == s)
    }

    pub fn add_prompt(
        &mut self,
        name: &str,
        text: &str,
        project: Option<&str>,
    ) -> Result<(), LibError> {
        let name = name.trim();
        if !valid_name(name) {
            return Err(LibError::BadName);
        }
        if !valid_text(text) {
            return Err(LibError::BadText);
        }
        if self.has_prompt(name, project) {
            return Err(LibError::Duplicate);
        }
        if self.prompts.len() >= MAX_PROMPTS {
            return Err(LibError::Full);
        }
        self.prompts.push(PromptTpl {
            name: name.into(),
            text: text.into(),
            project: scope(project),
        });
        Ok(())
    }

    /// Edita nombre y texto de la plantilla `old` del ámbito; renombrar a un nombre ya usado en ese ámbito se rechaza.
    pub fn edit_prompt(
        &mut self,
        old: &str,
        project: Option<&str>,
        new_name: &str,
        text: &str,
    ) -> Result<(), LibError> {
        let new_name = new_name.trim();
        if !valid_name(new_name) {
            return Err(LibError::BadName);
        }
        if !valid_text(text) {
            return Err(LibError::BadText);
        }
        let s = scope(project);
        let Some(i) = self
            .prompts
            .iter()
            .position(|p| p.name == old && p.project == s)
        else {
            return Err(LibError::NotFound);
        };
        if new_name != old && self.has_prompt(new_name, project) {
            return Err(LibError::Duplicate);
        }
        self.prompts[i].name = new_name.into();
        self.prompts[i].text = text.into();
        Ok(())
    }

    pub fn delete_prompt(&mut self, name: &str, project: Option<&str>) -> bool {
        let s = scope(project);
        let n = self.prompts.len();
        self.prompts.retain(|p| !(p.name == name && p.project == s));
        self.prompts.len() != n
    }

    pub fn add_layout(
        &mut self,
        name: &str,
        project: Option<&str>,
        layout: LayoutState,
        cmds: &BTreeMap<u32, String>,
    ) -> Result<(), LibError> {
        let name = name.trim();
        if !valid_name(name) {
            return Err(LibError::BadName);
        }
        let cmds = check_layout(&layout, cmds)?;
        if self.has_layout(name, project) {
            return Err(LibError::Duplicate);
        }
        if self.layouts.len() >= MAX_LAYOUTS {
            return Err(LibError::Full);
        }
        self.layouts.push(LayoutTpl {
            name: name.into(),
            project: scope(project),
            layout: template_layout(layout),
            cmds,
        });
        Ok(())
    }

    pub fn rename_layout(
        &mut self,
        old: &str,
        project: Option<&str>,
        new_name: &str,
    ) -> Result<(), LibError> {
        let new_name = new_name.trim();
        if !valid_name(new_name) {
            return Err(LibError::BadName);
        }
        let s = scope(project);
        let Some(i) = self
            .layouts
            .iter()
            .position(|p| p.name == old && p.project == s)
        else {
            return Err(LibError::NotFound);
        };
        if new_name != old && self.has_layout(new_name, project) {
            return Err(LibError::Duplicate);
        }
        self.layouts[i].name = new_name.into();
        Ok(())
    }

    pub fn delete_layout(&mut self, name: &str, project: Option<&str>) -> bool {
        let s = scope(project);
        let n = self.layouts.len();
        self.layouts.retain(|p| !(p.name == name && p.project == s));
        self.layouts.len() != n
    }
}

// --- Variables (S332) -----------------------------------------------------------------------------------------

/// Variable sin valor al expandir: la UI la pide al usuario.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VarFalta {
    Archivo,
    Seleccion,
    Proyecto,
}

impl VarFalta {
    pub fn nombre(self) -> &'static str {
        match self {
            VarFalta::Archivo => "archivo",
            VarFalta::Seleccion => "seleccion",
            VarFalta::Proyecto => "proyecto",
        }
    }
}

/// Valores disponibles para expandir; `None` = no hay (sin archivo abierto, sin selección…).
#[derive(Clone, Debug, Default)]
pub struct Ctx {
    pub archivo: Option<String>,
    pub seleccion: Option<String>,
    pub proyecto: Option<String>,
}

/// Expande `{archivo}`, `{seleccion}`, `{proyecto}`; `{{` y `}}` son llaves literales y cualquier otra `{…}` queda tal
/// cual. Una sola pasada: los valores sustituidos no se vuelven a interpretar. Si falta algún valor devuelve la lista
/// de variables sin valor (sin repetir, en orden de aparición).
pub fn expand(texto: &str, ctx: &Ctx) -> Result<String, Vec<VarFalta>> {
    let mut out = String::with_capacity(texto.len());
    let mut falta: Vec<VarFalta> = vec![];
    let mut it = texto.char_indices().peekable();
    while let Some((i, c)) = it.next() {
        match c {
            '{' if matches!(it.peek(), Some((_, '{'))) => {
                it.next();
                out.push('{');
            }
            '}' if matches!(it.peek(), Some((_, '}'))) => {
                it.next();
                out.push('}');
            }
            '{' => {
                let rest = &texto[i + 1..];
                let hit = rest.find('}');
                let var = hit.and_then(|e| match &rest[..e] {
                    "archivo" => Some((VarFalta::Archivo, &ctx.archivo)),
                    "seleccion" => Some((VarFalta::Seleccion, &ctx.seleccion)),
                    "proyecto" => Some((VarFalta::Proyecto, &ctx.proyecto)),
                    _ => None,
                });
                match (var, hit) {
                    (Some((v, val)), Some(e)) => {
                        match val {
                            Some(s) => out.push_str(s),
                            None if !falta.contains(&v) => falta.push(v),
                            None => {}
                        }
                        // salta el nombre y la llave de cierre
                        let end = i + 1 + e + 1;
                        while it.peek().is_some_and(|(j, _)| *j < end) {
                            it.next();
                        }
                    }
                    _ => out.push('{'),
                }
            }
            c => out.push(c),
        }
    }
    if falta.is_empty() {
        Ok(out)
    } else {
        Err(falta)
    }
}

// --- Almacén --------------------------------------------------------------------------------------------------

enum Msg {
    Save(Vec<u8>),
    Flush(Sender<()>),
}

/// `Library` persistida; se comparte por `Arc` y es seguro entre hilos.
pub struct LibraryStore {
    dir: PathBuf,
    lib: Mutex<Library>,
    read_only: bool,
    /// Aviso de la carga (archivo corrupto, entradas descartadas, versión mayor).
    warning: Option<String>,
    tx: OnceLock<Sender<Msg>>,
}

impl LibraryStore {
    /// Carga `<dir>/library.json` (nunca falla). Ilegible ⇒ vacío con aviso y el original queda como `.bad`; de versión
    /// mayor ⇒ vacío, solo lectura y el archivo intacto.
    pub fn open(dir: &Path) -> LibraryStore {
        let p = dir.join(FILE);
        let mut warning = None;
        let read = match std::fs::metadata(&p) {
            Ok(m) if m.len() > MAX_FILE => Ok(None), // demasiado grande: no se lee
            _ => std::fs::read(&p).map(Some),
        };
        let (lib, read_only) = match read {
            Err(_) => (Library::default(), false),
            Ok(None) => {
                let bad = free_bad_path_for(dir, FILE);
                let _ = std::fs::rename(&p, &bad);
                warning = Some(format!(
                    "{FILE} demasiado grande: copia en {}",
                    bad.display()
                ));
                (Library::default(), false)
            }
            Ok(Some(b)) => match Library::parse(&b) {
                Parsed::Ok(l, d) => {
                    if d > 0 {
                        warning = Some(format!(
                            "{FILE}: {d} plantilla(s) inválida(s) descartada(s)"
                        ));
                    }
                    (l, false)
                }
                Parsed::Newer => {
                    warning = Some(format!("{FILE} es de una versión más nueva: solo lectura"));
                    (Library::default(), true)
                }
                Parsed::Bad => {
                    let bad = free_bad_path_for(dir, FILE);
                    let _ = std::fs::rename(&p, &bad);
                    warning = Some(format!("{FILE} ilegible: copia en {}", bad.display()));
                    (Library::default(), false)
                }
            },
        };
        LibraryStore {
            dir: dir.to_path_buf(),
            lib: Mutex::new(lib),
            read_only,
            warning,
            tx: OnceLock::new(),
        }
    }

    pub fn read_only(&self) -> bool {
        self.read_only
    }

    pub fn warning(&self) -> Option<&str> {
        self.warning.as_deref()
    }

    pub fn snapshot(&self) -> Library {
        self.lib.lock_ok().clone()
    }

    /// Aplica `f` sobre una copia; si tiene éxito la confirma y encola el guardado. En solo lectura devuelve
    /// `Err(ReadOnly)` sin tocar nada.
    fn mutate(&self, f: impl FnOnce(&mut Library) -> Result<(), LibError>) -> Result<(), LibError> {
        if self.read_only {
            return Err(LibError::ReadOnly);
        }
        {
            let mut l = self.lib.lock_ok();
            let mut copia = l.clone();
            f(&mut copia)?;
            *l = copia;
            // Se encola con el cerrojo tomado: el orden de la cola es el de las mutaciones (si no, un guardado viejo
            // podría llegar después de uno nuevo y quedar en disco).
            self.save(l.to_json());
        }
        Ok(())
    }

    fn save(&self, bytes: Vec<u8>) {
        let tx = self.tx.get_or_init(|| {
            let (tx, rx) = channel::<Msg>();
            let dir = self.dir.clone();
            let _ = std::thread::Builder::new()
                .name("agm-library".into())
                .spawn(move || {
                    while let Ok(first) = rx.recv() {
                        let mut latest = None;
                        let mut acks: Vec<Sender<()>> = vec![];
                        let mut handle = |m: Msg| match m {
                            Msg::Save(b) => latest = Some(b),
                            Msg::Flush(a) => acks.push(a),
                        };
                        handle(first);
                        while let Ok(m) = rx.try_recv() {
                            handle(m);
                        }
                        if let Some(b) = latest {
                            let _ = write_atomic(&dir, FILE, &b); // si falla, sigue en memoria
                        }
                        for a in acks {
                            let _ = a.send(());
                        }
                    }
                });
            tx
        });
        let _ = tx.send(Msg::Save(bytes));
    }

    /// Espera a que se haya escrito todo lo pendiente (pruebas y cierre ordenado).
    pub fn flush(&self) {
        if let Some(tx) = self.tx.get() {
            let (a, r) = channel();
            if tx.send(Msg::Flush(a)).is_ok() {
                let _ = r.recv_timeout(Duration::from_secs(5));
            }
        }
    }

    pub fn add_prompt(
        &self,
        name: &str,
        text: &str,
        project: Option<&str>,
    ) -> Result<(), LibError> {
        self.mutate(|l| l.add_prompt(name, text, project))
    }
    pub fn edit_prompt(
        &self,
        old: &str,
        project: Option<&str>,
        new_name: &str,
        text: &str,
    ) -> Result<(), LibError> {
        self.mutate(|l| l.edit_prompt(old, project, new_name, text))
    }
    pub fn delete_prompt(&self, name: &str, project: Option<&str>) -> Result<(), LibError> {
        self.mutate(|l| {
            l.delete_prompt(name, project)
                .then_some(())
                .ok_or(LibError::NotFound)
        })
    }
    pub fn add_layout(
        &self,
        name: &str,
        project: Option<&str>,
        layout: LayoutState,
        cmds: &BTreeMap<u32, String>,
    ) -> Result<(), LibError> {
        self.mutate(|l| l.add_layout(name, project, layout, cmds))
    }
    pub fn rename_layout(
        &self,
        old: &str,
        project: Option<&str>,
        new_name: &str,
    ) -> Result<(), LibError> {
        self.mutate(|l| l.rename_layout(old, project, new_name))
    }
    pub fn delete_layout(&self, name: &str, project: Option<&str>) -> Result<(), LibError> {
        self.mutate(|l| {
            l.delete_layout(name, project)
                .then_some(())
                .ok_or(LibError::NotFound)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::Axis;
    use crate::state::{NodeState, PaneState};

    fn tmp(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("agm-library-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn ctx(a: Option<&str>, s: Option<&str>, p: Option<&str>) -> Ctx {
        Ctx {
            archivo: a.map(Into::into),
            seleccion: s.map(Into::into),
            proyecto: p.map(Into::into),
        }
    }

    fn panes(n: u32, claude: Option<u32>) -> Vec<PaneState> {
        (0..n)
            .map(|id| PaneState {
                id,
                session: format!("s{id}"),
                kind: if Some(id) == claude { "claude" } else { "bash" }.into(),
                ..Default::default()
            })
            .collect()
    }

    /// Layout 2×1 con 3 paneles: 0 | (1 / 2), proporción 0.3 en la raíz; el 1 es `claude`.
    fn tres() -> (LayoutState, BTreeMap<u32, String>) {
        let mut l = Layout::new();
        l.split(Axis::Horizontal);
        l.split(Axis::Vertical);
        let mut st = l.export(panes(3, Some(1)));
        if let NodeState::Split { ratio, .. } = &mut st.root {
            *ratio = 300_000;
        }
        let mut cmds = BTreeMap::new();
        cmds.insert(0, "pnpm dev".to_string());
        (st, cmds)
    }

    #[test]
    fn expand_sustituye_y_las_llaves_dobles_son_literales() {
        let c = ctx(Some("a.rs"), Some("sel"), Some("p"));
        assert_eq!(
            expand("lee {archivo} de {proyecto}: {seleccion}", &c).unwrap(),
            "lee a.rs de p: sel"
        );
        assert_eq!(
            expand("{{x}} y {{archivo}}", &c).unwrap(),
            "{x} y {archivo}"
        );
        assert_eq!(
            expand("{otra} { suelta } {", &c).unwrap(),
            "{otra} { suelta } {"
        );
        assert_eq!(expand("ñ{archivo}é", &c).unwrap(), "ña.rsé");
        assert_eq!(expand("", &c).unwrap(), "");
    }

    #[test]
    fn expand_no_reinterpreta_valores_y_lista_las_que_faltan() {
        let c = ctx(Some("{proyecto}"), None, None);
        assert_eq!(expand("{archivo}", &c).unwrap(), "{proyecto}");
        let e = expand(
            "{archivo} {seleccion} {seleccion} {proyecto}",
            &Ctx::default(),
        )
        .unwrap_err();
        assert_eq!(
            e,
            vec![VarFalta::Archivo, VarFalta::Seleccion, VarFalta::Proyecto]
        );
        assert_eq!(
            expand("{{archivo}} {archivo}", &Ctx::default()).unwrap_err(),
            vec![VarFalta::Archivo]
        );
    }

    #[test]
    fn nombres_y_textos_se_validan() {
        let mut l = Library::default();
        assert_eq!(l.add_prompt("", "x", None), Err(LibError::BadName));
        assert_eq!(l.add_prompt("   ", "x", None), Err(LibError::BadName));
        assert_eq!(l.add_prompt("a\nb", "x", None), Err(LibError::BadName));
        assert_eq!(
            l.add_prompt(&"n".repeat(61), "x", None),
            Err(LibError::BadName)
        );
        assert!(l.add_prompt(&"ñ".repeat(60), "x", None).is_ok());
        assert_eq!(
            l.add_prompt("t", &"x".repeat(8193), None),
            Err(LibError::BadText)
        );
        assert_eq!(l.add_prompt("t", "a\0b", None), Err(LibError::BadText));
        assert!(l.add_prompt("t", &"x".repeat(8192), None).is_ok());
        assert!(l.add_prompt("multi", "l1\nl2\n\tl3", None).is_ok());
    }

    #[test]
    fn duplicados_por_ambito_y_edicion() {
        let mut l = Library::default();
        l.add_prompt("rev", "global", None).unwrap();
        assert_eq!(l.add_prompt("rev", "otra", None), Err(LibError::Duplicate));
        l.add_prompt("rev", "proy", Some("/home/a/p")).unwrap(); // otro ámbito
        assert_eq!(
            l.add_prompt("rev", "x", Some("/home/a/p/")),
            Err(LibError::Duplicate)
        );
        l.add_prompt("otro", "o", None).unwrap();
        assert_eq!(
            l.edit_prompt("otro", None, "rev", "o"),
            Err(LibError::Duplicate)
        );
        assert_eq!(
            l.edit_prompt("nada", None, "z", "o"),
            Err(LibError::NotFound)
        );
        l.edit_prompt("otro", None, "nuevo", "texto 2").unwrap();
        assert_eq!(l.prompt("nuevo", None).unwrap().text, "texto 2");
        assert!(l.prompt("otro", None).is_none());
        l.edit_prompt("nuevo", None, "nuevo", "t3").unwrap(); // sin renombrar no es duplicado
        let v: Vec<_> = l
            .prompts_for(Some("/home/a/p"))
            .iter()
            .map(|p| p.text.as_str())
            .collect();
        assert_eq!(v, ["global", "t3", "proy"]);
        assert_eq!(l.prompts_for(Some("/home/a/q")).len(), 2);
        assert!(l.delete_prompt("rev", Some("/home/a/p")));
        assert!(!l.delete_prompt("rev", Some("/home/a/p")));
        assert!(l.prompt("rev", None).is_some());
    }

    #[test]
    fn plantilla_no_guarda_ni_hereda_la_conversacion() {
        let (mut layout, cmds) = tres();
        layout.panes[1].conversation_id = Some("ses-A".into());
        let mut lib = Library::default();
        lib.add_layout("dev", None, layout.clone(), &cmds).unwrap();
        assert!(lib.layouts[0].layout.panes[1].conversation_id.is_none());
        lib.layouts[0].layout = layout;
        let Parsed::Ok(back, 0) = Library::parse(&lib.to_json()) else {
            panic!()
        };
        assert!(back.layouts[0].layout.panes[1].conversation_id.is_none());
    }

    #[test]
    fn layout_exporta_importa_y_conserva_estructura_y_proporciones() {
        let (st, cmds) = tres();
        let mut l = Library::default();
        l.add_layout("dev", Some("/home/a/p"), st.clone(), &cmds)
            .unwrap();
        let Parsed::Ok(back, 0) = Library::parse(&l.to_json()) else {
            panic!()
        };
        let t = back.layout("dev", Some("/home/a/p")).unwrap();
        assert_eq!(t.layout, st);
        assert_eq!(t.cmds, cmds);
        let imp = Layout::import(&t.layout).unwrap();
        assert_eq!(imp.len(), 3);
        assert_eq!(
            imp.export(t.layout.panes.clone()).root,
            st.root,
            "proporciones intactas"
        );
    }

    #[test]
    fn layout_rechaza_mas_de_32_paneles_comandos_malos_y_duplicados() {
        let (st, mut cmds) = tres();
        let mut l = Library::default();
        let mut node = NodeState::Leaf { id: 0 };
        for id in 1..40 {
            node = NodeState::Split {
                axis: "h".into(),
                ratio: 500_000,
                a: Box::new(node),
                b: Box::new(NodeState::Leaf { id }),
            };
        }
        let big = LayoutState {
            root: node,
            focus: 0,
            next: 40,
            panes: panes(40, None),
            maximized: None,
        };
        assert_eq!(
            l.add_layout("big", None, big, &BTreeMap::new()),
            Err(LibError::BadLayout)
        );
        // comando en panel claude (1), en uno inexistente, largo y con control
        let largo = "x".repeat(201);
        for (id, c) in [(1, "ls"), (9, "ls"), (0, largo.as_str()), (0, "a\nb")] {
            cmds.clear();
            cmds.insert(id, c.to_string());
            assert_eq!(
                l.add_layout("c", None, st.clone(), &cmds),
                Err(LibError::BadCmd),
                "{id} {c}"
            );
        }
        cmds.clear();
        cmds.insert(2, "   ".into()); // en blanco = sin comando
        l.add_layout("ok", None, st.clone(), &cmds).unwrap();
        assert!(l.layout("ok", None).unwrap().cmds.is_empty());
        assert_eq!(
            l.add_layout("ok", None, st.clone(), &cmds),
            Err(LibError::Duplicate)
        );
        l.rename_layout("ok", None, "nuevo").unwrap();
        assert!(l.delete_layout("nuevo", None));
    }

    #[test]
    fn persiste_tras_reiniciar() {
        let d = tmp("persist");
        let s = LibraryStore::open(&d);
        assert!(s.warning().is_none());
        s.add_prompt("a", "uno {archivo}", None).unwrap();
        s.add_prompt("b", "dos", Some("/home/a/p")).unwrap();
        assert_eq!(s.add_prompt("a", "x", None), Err(LibError::Duplicate));
        let (st, cmds) = tres();
        s.add_layout("dev", None, st, &cmds).unwrap();
        s.edit_prompt("b", Some("/home/a/p"), "b2", "dos!").unwrap();
        s.delete_prompt("a", None).unwrap();
        s.flush();
        let snap = LibraryStore::open(&d).snapshot();
        assert_eq!(snap.prompts.len(), 1);
        assert_eq!(snap.prompt("b2", Some("/home/a/p")).unwrap().text, "dos!");
        assert_eq!(snap.layouts.len(), 1);
        assert!(!d.join("library.json.tmp").exists());
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn corrupto_pasa_a_bad_y_arranca_vacio_con_aviso() {
        let d = tmp("bad");
        std::fs::write(d.join(FILE), b"{ no es json").unwrap();
        let s = LibraryStore::open(&d);
        assert!(s.warning().unwrap().contains("ilegible"));
        assert!(s.snapshot().prompts.is_empty());
        assert_eq!(
            std::fs::read(d.join("library.json.bad")).unwrap(),
            b"{ no es json"
        );
        s.add_prompt("a", "x", None).unwrap();
        s.flush();
        assert_eq!(LibraryStore::open(&d).snapshot().prompts.len(), 1);
        std::fs::write(d.join(FILE), b"[1,2").unwrap(); // segundo corrupto: no pisa el .bad anterior
        LibraryStore::open(&d);
        assert!(d.join("library.json.bad.1").exists());
        assert!(d.join("library.json.bad").exists());
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn version_mayor_se_lee_sin_escribirse() {
        let d = tmp("newer");
        let orig = br#"{"version":99,"prompts":[{"name":"x","text":"y"}],"cosa_nueva":true}"#;
        std::fs::write(d.join(FILE), orig).unwrap();
        let s = LibraryStore::open(&d);
        assert!(s.read_only());
        assert!(s.warning().is_some());
        assert_eq!(s.add_prompt("a", "x", None), Err(LibError::ReadOnly));
        assert_eq!(s.delete_prompt("x", None), Err(LibError::ReadOnly));
        s.flush();
        assert_eq!(std::fs::read(d.join(FILE)).unwrap(), orig);
        assert!(!d.join("library.json.bad").exists());
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn parse_tolera_entradas_malas_y_versiones_antiguas() {
        let j = br#"{"version":1,"prompts":[
            {"name":"ok","text":"t"},
            {"name":"ok","text":"dup"},
            {"name":"","text":"t"},
            {"text":"sin nombre"},
            {"name":"ctl\u0001","text":"t"},
            7],
          "layouts":[{"name":"roto","layout":{"root":1}}]}"#;
        let Parsed::Ok(l, d) = Library::parse(j) else {
            panic!()
        };
        assert_eq!(l.prompts.len(), 1);
        assert_eq!(d, 6);
        assert_eq!(Library::parse(b"{}"), Parsed::Bad);
        assert_eq!(Library::parse(b"[]"), Parsed::Bad);
        assert_eq!(Library::parse(b""), Parsed::Bad);
        assert!(matches!(
            Library::parse(br#"{"version":0}"#),
            Parsed::Ok(_, 0)
        ));
    }

    #[test]
    fn qa155_comandos_con_controles_o_escapes_se_rechazan() {
        for mal in [
            "ls\nrm -rf x",
            "ls\r",
            "\x1b[200~ls",
            "\x1b]0;t\x07",
            "a\u{9b}31m",
            "a\x7fb",
            "a\0b",
            "   ",
        ] {
            let (st, _) = tres();
            let mut c = BTreeMap::new();
            c.insert(0u32, mal.to_string());
            let r = check_layout(&st, &c);
            // en blanco se descarta (Ok vacío); el resto es BadCmd
            if mal.trim().is_empty() {
                assert!(r.unwrap().is_empty());
            } else {
                assert_eq!(r, Err(LibError::BadCmd), "{mal:?}");
            }
        }
        let (st, _) = tres();
        let mut c = BTreeMap::new();
        c.insert(0u32, "x".repeat(201));
        assert_eq!(check_layout(&st, &c), Err(LibError::BadCmd));
        c.insert(0u32, "x".repeat(200));
        assert!(check_layout(&st, &c).is_ok());
        let mut c = BTreeMap::new();
        c.insert(1u32, "ls".to_string()); // panel claude
        assert_eq!(check_layout(&st, &c), Err(LibError::BadCmd));
        // texto: sin ESC (bracketed paste) ni NUL
        assert!(!valid_text("a\x1b[201~b"));
        assert!(!valid_text("a\0b"));
        assert!(valid_text("l1\nl2\tx"));
    }

    #[test]
    fn qa155_archivo_enorme_no_se_lee_y_pasa_a_bad() {
        let d = tmp("huge");
        let f = std::fs::File::create(d.join(FILE)).unwrap();
        f.set_len(MAX_FILE + 1).unwrap(); // disperso
        drop(f);
        let s = LibraryStore::open(&d);
        assert!(s.warning().unwrap().contains("grande"));
        assert!(s.snapshot().prompts.is_empty());
        assert!(d.join("library.json.bad").exists());
        assert!(!s.read_only());
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn qa155_topes_al_crear_coinciden_con_los_de_carga() {
        let mut l = Library::default();
        for i in 0..MAX_PROMPTS {
            l.add_prompt(&format!("p{i}"), "t", None).unwrap();
        }
        assert_eq!(l.add_prompt("otra", "t", None), Err(LibError::Full));
        let Parsed::Ok(l2, 0) = Library::parse(&l.to_json()) else {
            panic!()
        };
        assert_eq!(l2.prompts.len(), MAX_PROMPTS);
    }

    #[test]
    fn qa155_concurrencia_el_disco_queda_con_el_ultimo_estado() {
        let d = tmp("conc");
        let s = std::sync::Arc::new(LibraryStore::open(&d));
        let hs: Vec<_> = (0..8)
            .map(|t| {
                let s = s.clone();
                std::thread::spawn(move || {
                    for i in 0..25 {
                        s.add_prompt(&format!("t{t}-{i}"), "x", None).unwrap();
                        let _ = s.snapshot();
                    }
                })
            })
            .collect();
        for h in hs {
            h.join().unwrap();
        }
        s.flush();
        let disco = LibraryStore::open(&d).snapshot();
        assert_eq!(disco, s.snapshot());
        assert_eq!(disco.prompts.len(), 200);
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn qa155_expand_puede_traer_saltos_y_controles_desde_el_contexto() {
        // Documenta el comportamiento: expand no filtra los valores; la story 156 debe sanear antes de enviar teclas.
        let c = ctx(Some("a\nb"), Some("x\x1b[201~y"), None);
        let r = expand("{archivo}|{seleccion}", &c).unwrap();
        assert!(r.contains('\n') && r.contains('\x1b'));
    }
}
