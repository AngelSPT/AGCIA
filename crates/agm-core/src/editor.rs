//! Núcleo del editor (story 33, FR-17, R11, S37; architecture §8.3). Sin UI.
//!
//! [`Document`] guarda el texto en un `ropey::Rope` con `\n` internos y recuerda cómo estaba el fichero (codificación,
//! BOM, finales de línea dominantes, salto final) para restaurarlo byte a byte al guardar. Abrir y guardar sin editar
//! da los mismos bytes (mismo SHA-256); una edición solo cambia lo editado. Las situaciones que no se pueden guardar sin
//! perder información son SOLO LECTURA (binario, truncado, > 5 MiB, UTF-16/UTF-8 mal formado) o exigen confirmación
//! (finales de línea mezclados, S37) o conversión explícita (carácter no representable en Windows-1252).
//!
//! Guardado: carpetas de Windows en proceso (temporal en el mismo directorio + `ReplaceFileW`, que conserva atributos);
//! carpetas WSL con `0x0B WriteFile` por el helper compartido (nunca por UNC ni `wsl.exe`). En los dos casos el disco se
//! compara con `base_sha256` (cambió => [`SaveError::Conflict`], no se escribe nada). El documento NUNCA se marca limpio
//! hasta recibir `WriteOk` (y solo si ese `WriteOk` describe exactamente los bytes enviados).
use crate::tree::{HelperPool, Root, WriteFail};
pub use agm_proto::WriteOk;
use encoding_rs::WINDOWS_1252;
use ropey::Rope;
use sha2::{Digest, Sha256};
use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};

mod comparison;
pub use comparison::{ComparisonSnapshot, DiskComparison};

/// Tope editable: por encima, solo lectura.
pub const EDIT_MAX: u64 = 5 * 1024 * 1024;
/// NUL en estos primeros bytes => binario (misma regla que el visor).
const BINARY_SNIFF: usize = 8192;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    Utf8,
    /// UTF-8 con BOM (`EF BB BF`), conservado.
    Utf8Bom,
    /// UTF-16 LE con BOM (`FF FE`), conservado.
    Utf16Le,
    /// UTF-16 BE con BOM (`FE FF`), conservado.
    Utf16Be,
    /// Windows-1252 (también cubre Latin-1 sin pérdida: es biyectiva en los 256 bytes).
    Windows1252,
}

impl Encoding {
    pub fn label(self) -> &'static str {
        match self {
            Encoding::Utf8 => "UTF-8",
            Encoding::Utf8Bom => "UTF-8 con BOM",
            Encoding::Utf16Le => "UTF-16 LE",
            Encoding::Utf16Be => "UTF-16 BE",
            Encoding::Windows1252 => "Windows-1252",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Eol {
    Lf,
    CrLf,
    /// `\r` suelto (Mac clásico).
    Cr,
}

impl Eol {
    pub fn as_str(self) -> &'static str {
        match self {
            Eol::Lf => "\n",
            Eol::CrLf => "\r\n",
            Eol::Cr => "\r",
        }
    }
}

/// Por qué un documento no es editable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadOnly {
    /// NUL en los primeros 8 KiB (y no es UTF-16 con BOM).
    Binary,
    /// La lectura quedó truncada (p. ej. el tope de 2 MiB del visor): guardar destruiría el resto.
    Truncated,
    /// Más de [`EDIT_MAX`].
    TooLarge(u64),
    /// No se puede decodificar sin pérdida (UTF-16 con sustitutos sueltos o longitud impar, UTF-8 inválido tras un BOM).
    Undecodable(String),
}

impl std::fmt::Display for ReadOnly {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ReadOnly::Binary => write!(f, "archivo binario: solo lectura"),
            ReadOnly::Truncated => write!(
                f,
                "lectura truncada: solo lectura (guardar perdería el resto del fichero)"
            ),
            ReadOnly::TooLarge(n) => write!(
                f,
                "{n} B superan el tope editable de {EDIT_MAX} B: solo lectura"
            ),
            ReadOnly::Undecodable(m) => {
                write!(f, "no se puede decodificar sin pérdida ({m}): solo lectura")
            }
        }
    }
}

/// Avisos al abrir (no impiden editar).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Warning {
    /// No era UTF-8 válido ni tenía BOM: se asumió Windows-1252.
    AssumedWindows1252,
    /// Finales de línea mezclados (S37): guardar exige confirmar la normalización.
    MixedEol { crlf: usize, lf: usize, cr: usize },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveError {
    ReadOnly(ReadOnly),
    /// Finales de línea mezclados sin confirmar la normalización (S37).
    MixedEol,
    /// Un carácter no cabe en la codificación del fichero (convertir a UTF-8 con [`Document::set_encoding`]).
    Unmappable(char),
    /// El fichero cambió en disco (o apareció/desapareció): no se escribió nada.
    Conflict(String),
    Perm(String),
    Io(String),
}

impl std::fmt::Display for SaveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SaveError::ReadOnly(r) => write!(f, "{r}"),
            SaveError::MixedEol => write!(f, "el fichero mezcla finales de línea; confirma la normalización para guardarlo"),
            SaveError::Unmappable(c) => write!(f, "el carácter {c:?} no se puede representar en la codificación del fichero; conviértelo a UTF-8"),
            SaveError::Conflict(m) => write!(f, "conflicto: {m}"),
            SaveError::Perm(m) => write!(f, "sin permiso: {m}"),
            SaveError::Io(m) => write!(f, "error de E/S: {m}"),
        }
    }
}
impl std::error::Error for SaveError {}

impl From<WriteFail> for SaveError {
    fn from(w: WriteFail) -> Self {
        match w {
            WriteFail::Conflict(m) => SaveError::Conflict(m),
            WriteFail::Perm(m) => SaveError::Perm(m),
            WriteFail::Io(m) => SaveError::Io(m),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SaveOpts {
    /// Confirma normalizar los finales mezclados al dominante (S37).
    pub normalize_eol: bool,
    /// «Sobrescribir» tras un conflicto: se usa el hash ACTUAL del disco como esperado (el usuario lo decide
    /// explícitamente; un fichero borrado se recrea).
    pub overwrite: bool,
}

/// Bytes listos para escribir y la revisión del texto de la que salen (para decidir si queda limpio al recibir `WriteOk`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prepared {
    pub bytes: Vec<u8>,
    pub revision: u64,
    /// Se normalizaron finales mezclados al serializar.
    pub normalized: bool,
}

pub struct Document {
    buffer: Rope,
    pub encoding: Encoding,
    /// EOL dominante: con el que se escribe.
    pub eol: Eol,
    /// El fichero (y por tanto el guardado) termina con salto de línea. El `buffer` no lo incluye.
    pub final_newline: bool,
    /// SHA-256 (hex) de los bytes en disco cuando se leyó o guardó por última vez; `None` = fichero nuevo.
    pub base_sha256: Option<String>,
    /// Hay cambios sin guardar. Solo vuelve a `false` con un `WriteOk` válido.
    pub dirty: bool,
    /// El original mezclaba finales de línea (S37).
    pub mixed_eol: bool,
    pub read_only: Option<ReadOnly>,
    pub warnings: Vec<Warning>,
    revision: u64,
    undo: VecDeque<Step>,
    redo: Vec<Step>,
}

/// Una edición deshacible: en `at` había `removed` y ahora hay `inserted` (posiciones en caracteres).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Edit {
    at: usize,
    removed: String,
    inserted: String,
}

/// Selección guardada `(inicio de lo cambiado, posición del cursor)`, en caracteres (lo que devuelven `undo`/`redo`).
type Sel = (usize, usize);

/// Un paso de deshacer: una o varias ediciones que se deshacen/rehacen juntas.
/// `edits` está en orden de aplicación (de atrás hacia delante sobre posiciones originales en un `batch`).
/// Con una sola edición la selección se deriva de ella (comportamiento clásico); con varias se usan `before`/`after`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Step {
    edits: Vec<Edit>,
    before: Sel,
    after: Sel,
    /// Barrera: no se fusiona con ediciones posteriores (reemplazo externo, lotes).
    barrier: bool,
    /// Story 134 (QA): lote de solo inserciones sin salto de línea (teclear con varios cursores); el siguiente lote
    /// equivalente adyacente se fusiona con él, como teclear seguido con un solo cursor.
    typing: bool,
}

/// Tope de la pila de deshacer (por número de ediciones agrupadas).
const UNDO_MAX: usize = 5000;

fn sha_hex(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Normaliza `\r\n` y `\r` a `\n` contando cada tipo. Devuelve (texto, crlf, lf, cr).
fn normalize_eols(s: &str) -> (String, usize, usize, usize) {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let (mut crlf, mut lf, mut cr) = (0, 0, 0);
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'\r' if b.get(i + 1) == Some(&b'\n') => {
                crlf += 1;
                out.push(b'\n');
                i += 2;
                continue;
            }
            b'\r' => {
                cr += 1;
                out.push(b'\n');
            }
            b'\n' => {
                lf += 1;
                out.push(b'\n');
            }
            c => out.push(c),
        }
        i += 1;
    }
    // solo se sustituyen bytes ASCII por ASCII: sigue siendo UTF-8 válido
    (
        String::from_utf8(out).expect("UTF-8 conservado"),
        crlf,
        lf,
        cr,
    )
}

impl Document {
    /// Documento vacío para un fichero nuevo (UTF-8, LF, con salto final al guardar si tiene texto).
    pub fn new_file() -> Self {
        // O7 (QA 33): un fichero nuevo termina con salto de línea (convención POSIX); un documento nuevo VACÍO sigue
        // guardándose como 0 bytes (ver `to_bytes`). Un fichero existente conserva el suyo (se detecta al abrirlo).
        Document {
            buffer: Rope::new(),
            encoding: Encoding::Utf8,
            eol: Eol::Lf,
            final_newline: true,
            base_sha256: None,
            dirty: false,
            mixed_eol: false,
            read_only: None,
            warnings: vec![],
            revision: 0,
            undo: VecDeque::new(),
            redo: vec![],
        }
    }

    /// Interpreta bytes leídos del disco. `truncated` = la lectura no abarca todo el fichero; `total` = tamaño real.
    /// Nunca falla: lo que no se puede editar sin perder datos queda en `read_only`.
    pub fn from_bytes(data: &[u8], truncated: bool, total: u64) -> Self {
        let mut d = Document {
            base_sha256: Some(sha_hex(data)),
            ..Document::new_file()
        };
        if truncated {
            d.read_only = Some(ReadOnly::Truncated);
        } else if total > EDIT_MAX || data.len() as u64 > EDIT_MAX {
            d.read_only = Some(ReadOnly::TooLarge(total.max(data.len() as u64)));
        }
        let (enc, body) = match data {
            [0xEF, 0xBB, 0xBF, rest @ ..] => (Encoding::Utf8Bom, rest),
            [0xFF, 0xFE, rest @ ..] => (Encoding::Utf16Le, rest),
            [0xFE, 0xFF, rest @ ..] => (Encoding::Utf16Be, rest),
            _ => (Encoding::Utf8, data),
        };
        let utf16 = matches!(enc, Encoding::Utf16Le | Encoding::Utf16Be);
        if !utf16 && data.iter().take(BINARY_SNIFF).any(|&b| b == 0) {
            d.read_only = Some(ReadOnly::Binary); // prevalece sobre tope/truncado: no hay nada que mostrar
            return d;
        }
        d.encoding = enc;
        // Si la lectura está truncada, se decodifica lo que hay solo para mostrarlo (con pérdida si hace falta).
        let lossy_ok = d.read_only.is_some();
        let text: String = match enc {
            Encoding::Utf8 | Encoding::Utf8Bom => match std::str::from_utf8(body) {
                Ok(s) => s.to_string(),
                Err(_) if enc == Encoding::Utf8Bom => {
                    if !lossy_ok {
                        d.read_only =
                            Some(ReadOnly::Undecodable("UTF-8 inválido tras el BOM".into()));
                    }
                    String::from_utf8_lossy(body).into_owned()
                }
                Err(e) if lossy_ok && e.error_len().is_none() && e.valid_up_to() > 0 => {
                    // lectura cortada a mitad de un carácter UTF-8: se muestra hasta ahí
                    String::from_utf8_lossy(&body[..e.valid_up_to()]).into_owned()
                }
                Err(_) => {
                    d.encoding = Encoding::Windows1252;
                    d.warnings.push(Warning::AssumedWindows1252);
                    let (t, _) = WINDOWS_1252.decode_without_bom_handling(body);
                    t.into_owned()
                }
            },
            Encoding::Windows1252 => unreachable!("solo se asigna tras decodificar"),
            Encoding::Utf16Le | Encoding::Utf16Be => {
                let e = if enc == Encoding::Utf16Le {
                    encoding_rs::UTF_16LE
                } else {
                    encoding_rs::UTF_16BE
                };
                match e.decode_without_bom_handling_and_without_replacement(body) {
                    Some(t) => t.into_owned(),
                    None => {
                        if !lossy_ok {
                            d.read_only = Some(ReadOnly::Undecodable(format!(
                                "{} mal formado (sustituto suelto o longitud impar)",
                                enc.label()
                            )));
                        }
                        e.decode_without_bom_handling(body).0.into_owned()
                    }
                }
            }
        };
        let (mut norm, crlf, lf, cr) = normalize_eols(&text);
        let kinds = [crlf, lf, cr].iter().filter(|&&n| n > 0).count();
        d.mixed_eol = kinds > 1;
        if d.mixed_eol {
            d.warnings.push(Warning::MixedEol { crlf, lf, cr });
        }
        // dominante; con empate gana LF, luego CRLF, luego CR
        d.eol = if crlf > lf && crlf >= cr {
            Eol::CrLf
        } else if cr > lf && cr > crlf {
            Eol::Cr
        } else {
            Eol::Lf
        };
        d.final_newline = norm.ends_with('\n');
        if d.final_newline {
            norm.pop();
        }
        d.buffer = Rope::from_str(&norm);
        d
    }

    /// Lee y abre `full` (ruta en el sistema de `root`) con tope [`EDIT_MAX`]. Bloqueante: hilo de fondo.
    pub fn load(root: &Root, full: &str, pool: &HelperPool) -> Result<Document, String> {
        let (data, truncated, total) = match root {
            Root::Wsl { distro, .. } => pool.read_file(distro, full, EDIT_MAX + 1)?,
            Root::Local { .. } => read_local(Path::new(full), EDIT_MAX + 1)?,
        };
        Ok(Document::from_bytes(&data, truncated, total))
    }

    // ----- texto -----

    /// Texto completo con `\n` internos (sin el salto final).
    pub fn text(&self) -> String {
        self.buffer.to_string()
    }
    pub fn len_chars(&self) -> usize {
        self.buffer.len_chars()
    }
    pub fn len_lines(&self) -> usize {
        self.buffer.len_lines()
    }
    /// Línea `i` (sin su salto).
    pub fn line(&self, i: usize) -> Option<String> {
        (i < self.buffer.len_lines()).then(|| {
            // una sola asignación: se recorta el salto sobre el `String` ya creado (story 92, FR-74c)
            let mut s = self.buffer.line(i).to_string();
            while s.ends_with('\n') {
                s.pop();
            }
            s
        })
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }

    fn editable(&self) -> Result<(), SaveError> {
        self.read_only
            .clone()
            .map_or(Ok(()), |r| Err(SaveError::ReadOnly(r)))
    }
    fn touched(&mut self) {
        self.revision += 1;
        self.dirty = true;
    }

    /// Sustituye el rango de caracteres `range` por `text` (los `\r\n`/`\r` del texto se normalizan a `\n`).
    pub fn replace(&mut self, range: Range<usize>, text: &str) -> Result<(), SaveError> {
        self.editable()?;
        let n = self.buffer.len_chars();
        let (s, e) = (range.start.min(n), range.end.min(n));
        let (text, ..) = normalize_eols(text);
        let removed = if s < e {
            self.buffer.slice(s..e).to_string()
        } else {
            String::new()
        };
        self.apply(s, e, &text);
        if s < e || !text.is_empty() {
            self.record(Edit {
                at: s,
                removed,
                inserted: text,
            });
        }
        Ok(())
    }

    /// Aplica el cambio al `Rope` (sin historia) y marca el documento como modificado.
    fn apply(&mut self, s: usize, e: usize, text: &str) {
        if self.apply_raw(s, e, text) {
            self.touched();
        }
    }

    /// Cambia el `Rope` sin tocar `revision`/`dirty`; `true` si hubo cambio.
    fn apply_raw(&mut self, s: usize, e: usize, text: &str) -> bool {
        if s < e {
            self.buffer.remove(s..e);
        }
        if !text.is_empty() {
            self.buffer.insert(s, text);
        }
        s < e || !text.is_empty()
    }

    /// Anota una edición agrupando las que se encadenan: teclear seguido (sin pasar por un salto de línea) y borrar con
    /// retroceso/suprimir seguidos forman un solo paso de deshacer. Solo se fusiona con pasos de 1 `Edit` sin barrera.
    fn record(&mut self, ed: Edit) {
        self.redo.clear();
        if let Some(step) = self.undo.back_mut() {
            if !step.barrier && step.edits.len() == 1 {
                let last = &mut step.edits[0];
                let typing = last.removed.is_empty()
                    && ed.removed.is_empty()
                    && !last.inserted.ends_with('\n')
                    && !ed.inserted.contains('\n')
                    && ed.at == last.at + last.inserted.chars().count();
                let back = last.inserted.is_empty()
                    && ed.inserted.is_empty()
                    && !ed.removed.contains('\n')
                    && !last.removed.contains('\n')
                    && ed.at + ed.removed.chars().count() == last.at;
                let fwd = last.inserted.is_empty()
                    && ed.inserted.is_empty()
                    && !ed.removed.contains('\n')
                    && !last.removed.contains('\n')
                    && ed.at == last.at;
                if typing {
                    last.inserted.push_str(&ed.inserted);
                    return;
                } else if back {
                    last.removed.insert_str(0, &ed.removed);
                    last.at = ed.at;
                    return;
                } else if fwd {
                    last.removed.push_str(&ed.removed);
                    return;
                }
            }
        }
        self.push_step(Step {
            edits: vec![ed],
            before: (0, 0),
            after: (0, 0),
            barrier: false,
            typing: false,
        });
    }

    fn push_step(&mut self, st: Step) {
        self.undo.push_back(st);
        if self.undo.len() > UNDO_MAX {
            self.undo.pop_front();
        }
    }

    /// Aplica varias ediciones como UN paso de deshacer (`revision` +1). Los rangos (en caracteres) se refieren al
    /// texto ORIGINAL, no pueden solaparse ni salirse del documento; si no es así devuelve error sin cambiar nada.
    /// Tras aplicar, `sel_after` es la selección que devuelve `redo`. Los `\r\n`/`\r` de los textos se normalizan.
    pub fn batch(
        &mut self,
        edits: &[(Range<usize>, String)],
        sel_after: (usize, usize),
    ) -> Result<(), SaveError> {
        self.batch_inner(edits, sel_after, false)
    }

    /// Como [`Document::batch`] para teclear con varios cursores: si el paso anterior fue otro lote de solo inserciones
    /// (sin saltos de línea) y cada inserción nueva empieza donde terminó la anterior, se fusiona con él (un Ctrl+Z
    /// deshace la palabra entera en todos los cursores, igual que con un solo cursor).
    pub fn batch_typing(
        &mut self,
        edits: &[(Range<usize>, String)],
        sel_after: (usize, usize),
    ) -> Result<(), SaveError> {
        self.batch_inner(edits, sel_after, true)
    }

    fn batch_inner(
        &mut self,
        edits: &[(Range<usize>, String)],
        sel_after: (usize, usize),
        typing: bool,
    ) -> Result<(), SaveError> {
        self.editable()?;
        let n = self.buffer.len_chars();
        let mut v: Vec<(usize, usize, String)> = Vec::with_capacity(edits.len());
        for (r, t) in edits {
            if r.start > r.end || r.end > n {
                return Err(SaveError::Io(format!(
                    "rango de edición fuera de documento: {}..{} (longitud {n})",
                    r.start, r.end
                )));
            }
            let (t, ..) = normalize_eols(t);
            if r.start < r.end || !t.is_empty() {
                v.push((r.start, r.end, t));
            }
        }
        v.sort_by_key(|e| (e.0, e.1));
        if v.windows(2).any(|w| w[1].0 < w[0].1) {
            return Err(SaveError::Io("rangos de edición solapados".into()));
        }
        let Some(first) = v.first() else {
            return Ok(());
        };
        let before = (first.0, first.1);
        // ¿solo inserciones sin salto de línea que continúan el lote de tecleo anterior?
        let pure = typing
            && v.iter()
                .all(|e| e.0 == e.1 && !e.2.is_empty() && !e.2.contains('\n'));
        let merge = pure
            && self.undo.back().is_some_and(|l| {
                l.typing && l.edits.len() == v.len() && {
                    let mut shift = 0;
                    l.edits.iter().rev().zip(&v).all(|(le, e)| {
                        shift += le.inserted.chars().count();
                        e.0 == le.at + shift
                    })
                }
            });
        let mut steps = Vec::with_capacity(v.len());
        for (s, e, t) in v.into_iter().rev() {
            let removed = if s < e {
                self.buffer.slice(s..e).to_string()
            } else {
                String::new()
            };
            if s < e {
                self.buffer.remove(s..e);
            }
            if !t.is_empty() {
                self.buffer.insert(s, &t);
            }
            steps.push(Edit {
                at: s,
                removed,
                inserted: t,
            });
        }
        self.touched();
        self.redo.clear();
        if merge {
            // `steps` va de atrás hacia delante, igual que las ediciones del paso anterior
            if let Some(l) = self.undo.back_mut() {
                for (le, ne) in l.edits.iter_mut().zip(steps) {
                    le.inserted.push_str(&ne.inserted);
                }
                l.after = sel_after;
            }
            return Ok(());
        }
        self.push_step(Step {
            edits: steps,
            before,
            after: sel_after,
            barrier: true,
            typing: pure,
        });
        Ok(())
    }

    /// Adopta `new_text` como contenido del documento (recarga externa): una sola edición (prefijo/sufijo común)
    /// con barrera de agrupación y deshacible. No marca el documento como sucio por sí misma (el texto coincide con
    /// el disco); deshacerla sí lo deja sucio (R11).
    pub fn adopt_external(&mut self, new_text: &str) -> Result<(), SaveError> {
        self.editable()?;
        let (new, ..) = normalize_eols(new_text);
        let old = self.buffer.to_string();
        if old == new {
            return Ok(());
        }
        let (o, nw): (Vec<char>, Vec<char>) = (old.chars().collect(), new.chars().collect());
        let max = o.len().min(nw.len());
        let mut pre = 0;
        while pre < max && o[pre] == nw[pre] {
            pre += 1;
        }
        let mut suf = 0;
        while suf < max - pre && o[o.len() - 1 - suf] == nw[nw.len() - 1 - suf] {
            suf += 1;
        }
        let removed: String = o[pre..o.len() - suf].iter().collect();
        let inserted: String = nw[pre..nw.len() - suf].iter().collect();
        let was_dirty = self.dirty;
        let (rs, re) = (pre, pre + removed.chars().count());
        self.apply(rs, re, &inserted);
        self.dirty = was_dirty;
        self.redo.clear();
        let ins_end = pre + inserted.chars().count();
        self.push_step(Step {
            edits: vec![Edit {
                at: pre,
                removed,
                inserted,
            }],
            before: (pre, re),
            after: (pre, ins_end),
            barrier: true,
            typing: false,
        });
        Ok(())
    }

    /// Story 145 (FR-102): recarga silenciosa de `new` (leído del disco) sobre ESTE documento conservando la pila de
    /// deshacer/rehacer: el texto entra como UNA edición deshacible (`adopt_external`) y los metadatos de disco (hash
    /// base, codificación, EOL, salto final, avisos) pasan a ser los de `new`. Devuelve `false` sin tocar nada si no
    /// aplica (este documento tiene cambios locales o es de solo lectura, o `new` no es editable): el llamador instala
    /// `new` tal cual. El documento NO queda sucio; deshacer la recarga sí lo ensucia y guardar usa el hash nuevo (R97).
    pub fn adopt_reload(&mut self, new: &Document) -> bool {
        if self.dirty || self.read_only.is_some() || new.read_only.is_some() {
            return false;
        }
        if self.adopt_external(&new.text()).is_err() {
            return false;
        }
        self.encoding = new.encoding;
        self.eol = new.eol;
        self.final_newline = new.final_newline;
        self.base_sha256 = new.base_sha256.clone();
        self.mixed_eol = new.mixed_eol;
        self.warnings = new.warnings.clone();
        true
    }

    /// Deshace el último paso. Devuelve `(inicio de lo cambiado, posición del cursor)` en caracteres. El documento sigue SUCIO
    /// aunque el texto vuelva al guardado: solo un `WriteOk` válido limpia (R11).
    pub fn undo(&mut self) -> Option<(usize, usize)> {
        if self.read_only.is_some() {
            return None;
        }
        let st = self.undo.pop_back()?;
        let mut changed = false;
        for ed in st.edits.iter().rev() {
            let end = ed.at + ed.inserted.chars().count();
            changed |= self.apply_raw(ed.at, end, &ed.removed);
        }
        if changed {
            self.touched();
        }
        let sel = match st.edits.as_slice() {
            [ed] => (ed.at, ed.at + ed.removed.chars().count()),
            _ => st.before,
        };
        self.redo.push(st);
        Some(sel)
    }

    /// Rehace el último paso deshecho; devuelve `(inicio de lo cambiado, posición del cursor)`.
    pub fn redo(&mut self) -> Option<(usize, usize)> {
        if self.read_only.is_some() {
            return None;
        }
        let st = self.redo.pop()?;
        let mut changed = false;
        for ed in st.edits.iter() {
            let end = ed.at + ed.removed.chars().count();
            changed |= self.apply_raw(ed.at, end, &ed.inserted);
        }
        if changed {
            self.touched();
        }
        let sel = match st.edits.as_slice() {
            [ed] => (ed.at, ed.at + ed.inserted.chars().count()),
            _ => st.after,
        };
        self.undo.push_back(st);
        Some(sel)
    }
    /// Ediciones del paso que deshará `undo` (0 = nada que deshacer); más de una = paso agrupado (`batch`).
    pub fn undo_step_edits(&self) -> usize {
        self.undo.back().map_or(0, |s| s.edits.len())
    }
    /// Ediciones del paso que rehará `redo`.
    pub fn redo_step_edits(&self) -> usize {
        self.redo.last().map_or(0, |s| s.edits.len())
    }
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Carácter en la posición `i` (en caracteres).
    pub fn char_at(&self, i: usize) -> Option<char> {
        (i < self.buffer.len_chars()).then(|| self.buffer.char(i))
    }
    /// Texto del rango (en caracteres).
    pub fn slice(&self, r: Range<usize>) -> String {
        let n = self.buffer.len_chars();
        self.buffer.slice(r.start.min(n)..r.end.min(n)).to_string()
    }
    pub fn line_to_char(&self, line: usize) -> usize {
        self.buffer
            .line_to_char(line.min(self.buffer.len_lines().saturating_sub(1)))
    }
    pub fn char_to_line(&self, ch: usize) -> usize {
        self.buffer.char_to_line(ch.min(self.buffer.len_chars()))
    }
    /// Longitud en caracteres de la línea `i` (sin su salto).
    pub fn line_len(&self, i: usize) -> usize {
        if i >= self.buffer.len_lines() {
            return 0;
        }
        let l = self.buffer.line(i);
        let n = l.len_chars();
        if n > 0 && l.char(n - 1) == '\n' {
            n - 1
        } else {
            n
        }
    }
    pub fn char_to_utf16(&self, ch: usize) -> usize {
        self.buffer
            .char_to_utf16_cu(ch.min(self.buffer.len_chars()))
    }
    pub fn utf16_to_char(&self, u: usize) -> usize {
        self.buffer
            .utf16_cu_to_char(u.min(self.buffer.len_utf16_cu()))
    }
    pub fn len_utf16(&self) -> usize {
        self.buffer.len_utf16_cu()
    }
}

impl Document {
    pub fn insert(&mut self, at: usize, text: &str) -> Result<(), SaveError> {
        self.replace(at..at, text)
    }
    pub fn remove(&mut self, range: Range<usize>) -> Result<(), SaveError> {
        self.replace(range, "")
    }

    pub fn set_eol(&mut self, eol: Eol) -> Result<(), SaveError> {
        self.editable()?;
        if self.eol != eol {
            self.eol = eol;
            self.touched();
        }
        Ok(())
    }
    pub fn set_final_newline(&mut self, on: bool) -> Result<(), SaveError> {
        self.editable()?;
        if self.final_newline != on {
            self.final_newline = on;
            self.touched();
        }
        Ok(())
    }
    /// Cambia la codificación con la que se guardará (p. ej. a UTF-8 si hay caracteres no representables).
    pub fn set_encoding(&mut self, enc: Encoding) -> Result<(), SaveError> {
        self.editable()?;
        if self.encoding != enc {
            self.encoding = enc;
            self.touched();
        }
        Ok(())
    }

    // ----- serialización y guardado -----

    // El salto final por defecto no convierte un archivo nuevo vacío en un fichero de 1 byte (O7).
    fn writes_final_newline(&self) -> bool {
        self.final_newline && !(self.base_sha256.is_none() && self.buffer.len_chars() == 0)
    }

    /// Bytes que se escribirían ahora: texto con el EOL dominante, salto final y codificación (con BOM) restaurados.
    pub fn to_bytes(&self, opts: SaveOpts) -> Result<Vec<u8>, SaveError> {
        self.editable()?;
        if self.mixed_eol && !opts.normalize_eol {
            return Err(SaveError::MixedEol);
        }
        let eol = self.eol.as_str();
        let mut text = String::with_capacity(
            self.buffer.len_bytes() + self.buffer.len_lines() * eol.len() + 2,
        );
        for chunk in self.buffer.chunks() {
            if eol == "\n" {
                text.push_str(chunk);
            } else {
                for (i, part) in chunk.split('\n').enumerate() {
                    if i > 0 {
                        text.push_str(eol);
                    }
                    text.push_str(part);
                }
            }
        }
        if self.writes_final_newline() {
            text.push_str(eol);
        }
        Ok(match self.encoding {
            Encoding::Utf8 => text.into_bytes(),
            Encoding::Utf8Bom => [&[0xEF, 0xBB, 0xBF][..], text.as_bytes()].concat(),
            Encoding::Utf16Le => std::iter::once(0xFEFFu16)
                .chain(text.encode_utf16())
                .flat_map(u16::to_le_bytes)
                .collect(),
            Encoding::Utf16Be => std::iter::once(0xFEFFu16)
                .chain(text.encode_utf16())
                .flat_map(u16::to_be_bytes)
                .collect(),
            Encoding::Windows1252 => {
                let (bytes, _, unmappable) = WINDOWS_1252.encode(&text);
                if unmappable {
                    // el primer carácter que no cabe (encode lo sustituiría por `&#N;`, corrompiendo el fichero)
                    let bad = text
                        .chars()
                        .find(|c| WINDOWS_1252.encode(c.encode_utf8(&mut [0; 4])).2)
                        .unwrap_or('\u{FFFD}');
                    return Err(SaveError::Unmappable(bad));
                }
                bytes.into_owned()
            }
        })
    }

    pub fn prepare_save(&self, opts: SaveOpts) -> Result<Prepared, SaveError> {
        Ok(Prepared {
            bytes: self.to_bytes(opts)?,
            revision: self.revision,
            normalized: self.mixed_eol,
        })
    }

    /// Registra el `WriteOk` del helper/disco. Solo si describe exactamente los bytes enviados se actualiza
    /// `base_sha256`; el documento queda limpio únicamente si no se editó mientras se guardaba.
    pub fn mark_saved(&mut self, p: &Prepared, ok: &WriteOk) -> Result<(), SaveError> {
        if ok.size != p.bytes.len() as u64 || !ok.sha256.eq_ignore_ascii_case(&sha_hex(&p.bytes)) {
            return Err(SaveError::Io(
                "el WriteOk no coincide con los bytes enviados: el documento sigue sin guardar"
                    .into(),
            ));
        }
        self.base_sha256 = Some(ok.sha256.to_ascii_lowercase());
        if p.normalized {
            self.mixed_eol = false;
            self.warnings
                .retain(|w| !matches!(w, Warning::MixedEol { .. }));
        }
        if p.revision == self.revision {
            self.dirty = false;
        }
        Ok(())
    }

    /// Guarda en `full` (ruta en el sistema de `root`). Bloqueante: hilo de fondo. Solo `Ok` deja el documento limpio.
    pub fn save(
        &mut self,
        root: &Root,
        full: &str,
        pool: &HelperPool,
        opts: SaveOpts,
    ) -> Result<(), SaveError> {
        let p = self.prepare_save(opts)?;
        let ok = commit(
            root,
            full,
            pool,
            &p,
            self.base_sha256.as_deref(),
            opts.overwrite,
        )?;
        self.mark_saved(&p, &ok)
    }

    /// Hash que el documento cree que hay en disco (para escribir en un hilo de fondo con [`commit`]).
    pub fn base(&self) -> Option<String> {
        self.base_sha256.clone()
    }
}

/// Escribe los bytes ya preparados (sin tocar el documento): para hilos de fondo. `base` = hash esperado en disco;
/// `overwrite` = usar el hash ACTUAL del disco (el usuario eligió sobrescribir). El llamador aplica el resultado con
/// [`Document::mark_saved`] en el hilo del documento.
pub fn commit(
    root: &Root,
    full: &str,
    pool: &HelperPool,
    p: &Prepared,
    base: Option<&str>,
    overwrite: bool,
) -> Result<WriteOk, SaveError> {
    let expect = if overwrite {
        disk_sha(root, full, pool)?
    } else {
        base.map(str::to_string)
    };
    let create = expect.is_none();
    let r = match root {
        Root::Wsl { distro, .. } => pool
            .write_file(distro, full, expect.as_deref(), create, &p.bytes)
            .map_err(SaveError::from),
        Root::Local { .. } => save_local(Path::new(full), &p.bytes, expect.as_deref(), create),
    };
    match r {
        Ok(ok) => Ok(ok),
        // O8 (QA 33): tras un timeout/caída del helper a mitad de guardado el fichero pudo escribirse igualmente; el
        // siguiente guardado vería «cambió en disco». Si el disco ya contiene EXACTAMENTE los bytes que íbamos a
        // escribir, ese guardado anterior terminó bien: se acepta con el hash real leído (no se inventa un WriteOk).
        Err(SaveError::Conflict(m)) => match disk_sha(root, full, pool) {
            Ok(Some(h)) if h == sha_hex(&p.bytes) => Ok(WriteOk {
                size: p.bytes.len() as u64,
                sha256: h,
            }),
            _ => Err(SaveError::Conflict(m)),
        },
        Err(e) => Err(e),
    }
}

/// SHA-256 del contenido actual del disco (`None` = no existe). Para «sobrescribir» tras un conflicto.
fn disk_sha(root: &Root, full: &str, pool: &HelperPool) -> Result<Option<String>, SaveError> {
    const CAP: u64 = 16 * 1024 * 1024;
    let r = match root {
        Root::Wsl { distro, .. } => match pool.read_file_code(distro, full, CAP) {
            // O5 (QA 33): «no existe» se reconoce por el `code` del helper, no por el texto del error
            Err((Some(c), _)) if c == agm_proto::CODE_NOENT => return Ok(None),
            // D3 (QA 34): un helper anterior no envía `code`; respaldo por el texto del error (ENOENT)
            Err((None, m)) if m.contains("No such file") || m.contains("os error 2") => {
                return Ok(None)
            }
            Err((_, m)) => Err(m),
            Ok(v) => Ok(v),
        },
        Root::Local { .. } => match std::fs::symlink_metadata(full) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            _ => read_local(Path::new(full), CAP),
        },
    };
    match r {
        Ok((data, false, _)) => Ok(Some(sha_hex(&data))),
        Ok(_) => Err(SaveError::Io(
            "el fichero en disco es demasiado grande para sobrescribirlo".into(),
        )),
        Err(m) => Err(SaveError::Io(m)),
    }
}

/// Lee hasta `max` bytes de un fichero local regular (sigue symlinks). Devuelve (datos, truncado, tamaño total).
fn read_local(path: &Path, max: u64) -> Result<(Vec<u8>, bool, u64), String> {
    let f = std::fs::File::open(path)
        .map_err(|e| format!("no se pudo abrir {}: {e}", path.display()))?;
    let meta = f.metadata().map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("no es un fichero regular".into());
    }
    let mut buf = Vec::with_capacity(meta.len().min(max) as usize);
    f.take(max)
        .read_to_end(&mut buf)
        .map_err(|e| e.to_string())?;
    Ok((buf, meta.len() > max.min(meta.len()), meta.len()))
}

// ---------------------------------------------------------------------------------------------
// Guardado local (carpetas de Windows; en Linux solo para pruebas y desarrollo)
// ---------------------------------------------------------------------------------------------

fn local_err(ctx: &str, e: io::Error) -> SaveError {
    let m = format!("{ctx}: {e}");
    if e.kind() == io::ErrorKind::PermissionDenied {
        SaveError::Perm(m)
    } else {
        SaveError::Io(m)
    }
}

/// Escritura atómica local (ver el módulo). Sin simulación de fallos: ver [`save_local_with`].
pub fn save_local(
    path: &Path,
    data: &[u8],
    expect: Option<&str>,
    create: bool,
) -> Result<WriteOk, SaveError> {
    save_local_with(path, data, expect, create, &|| Ok(()))
}

/// Como [`save_local`], con un gancho que se ejecuta con el temporal ya escrito y antes del reemplazo (las pruebas lo
/// usan para simular una caída o un cambio concurrente).
pub fn save_local_with(
    path: &Path,
    data: &[u8],
    expect: Option<&str>,
    create: bool,
    before_replace: &dyn Fn() -> io::Result<()>,
) -> Result<WriteOk, SaveError> {
    // símbolos: se escribe el destino y el enlace se conserva (misma política que el helper y el visor)
    let target: PathBuf = match std::fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_symlink() => std::fs::canonicalize(path)
            .map_err(|e| local_err("el enlace simbólico no se puede resolver", e))?,
        Ok(_) => path.to_path_buf(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            if create {
                return create_local(path, data, before_replace);
            }
            return Err(if expect.is_some() {
                SaveError::Conflict("el fichero ya no existe (lo borró otro proceso)".into())
            } else {
                SaveError::Io("el fichero no existe y no se pidió crearlo".into())
            });
        }
        Err(e) => return Err(local_err("no se pudo consultar la ruta", e)),
    };
    let meta =
        std::fs::metadata(&target).map_err(|e| local_err("no se pudo consultar el destino", e))?;
    if !meta.is_file() {
        return Err(SaveError::Io(if meta.is_dir() {
            "es un directorio".into()
        } else {
            "no es un fichero regular".into()
        }));
    }
    let cur = std::fs::read(&target).map_err(|e| local_err("no se pudo leer el destino", e))?;
    match expect {
        None => {
            return Err(SaveError::Conflict(
                "el fichero ya existe en disco y no se esperaba".into(),
            ))
        }
        Some(h) if !h.eq_ignore_ascii_case(&sha_hex(&cur)) => {
            return Err(SaveError::Conflict(
                "el fichero cambió en disco desde que se abrió".into(),
            ))
        }
        Some(_) => {}
    }
    // solo lectura (atributo de Windows o modo Unix): error claro; ReplaceFileW/rename lo reemplazarían igualmente
    if meta.permissions().readonly() {
        return Err(SaveError::Perm("el fichero es de solo lectura".into()));
    }
    std::fs::OpenOptions::new()
        .write(true)
        .open(&target)
        .map_err(|e| local_err("sin permiso de escritura en el fichero", e))?;
    let (tmp_path, tmp) = make_temp(&target)?;
    let tp = &tmp_path;
    let r = (move || -> Result<(), SaveError> {
        let mut tmp = tmp;
        tmp.write_all(data)
            .map_err(|e| local_err("escritura del temporal", e))?;
        #[cfg(unix)]
        tmp.set_permissions(meta.permissions())
            .map_err(|e| local_err("chmod del temporal", e))?;
        tmp.sync_all()
            .map_err(|e| local_err("fsync del temporal", e))?;
        drop(tmp); // cierra el handle antes de reemplazar (Windows)
        before_replace().map_err(|e| local_err("fallo simulado antes del reemplazo", e))?;
        // el original no debe haber cambiado desde la comparación
        match std::fs::metadata(&target) {
            Ok(now) if now.len() == meta.len() && now.modified().ok() == meta.modified().ok() => {}
            _ => {
                return Err(SaveError::Conflict(
                    "el fichero cambió en disco mientras se guardaba".into(),
                ))
            }
        }
        replace_file(tp, &target)
    })();
    finish_local(r, &tmp_path, data)
}

fn create_local(
    path: &Path,
    data: &[u8],
    before_replace: &dyn Fn() -> io::Result<()>,
) -> Result<WriteOk, SaveError> {
    let dir = path
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .ok_or_else(|| SaveError::Io("la ruta no tiene directorio".into()))?;
    match std::fs::metadata(dir) {
        Ok(m) if m.is_dir() => {}
        Ok(_) => {
            return Err(SaveError::Io(
                "el directorio padre no es un directorio".into(),
            ))
        }
        Err(e) => return Err(local_err("el directorio padre no es accesible", e)),
    }
    let (tmp_path, tmp) = make_temp(path)?;
    let tp = &tmp_path;
    let r = (move || -> Result<(), SaveError> {
        let mut tmp = tmp;
        tmp.write_all(data)
            .map_err(|e| local_err("escritura del temporal", e))?;
        tmp.sync_all()
            .map_err(|e| local_err("fsync del temporal", e))?;
        drop(tmp);
        before_replace().map_err(|e| local_err("fallo simulado antes del reemplazo", e))?;
        // `hard_link` no pisa un destino existente; si el sistema de ficheros no lo soporta, se recurre a comprobar + rename
        match std::fs::hard_link(tp, path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Err(SaveError::Conflict(
                "el fichero apareció en disco mientras se guardaba".into(),
            )),
            Err(_) if path.exists() => Err(SaveError::Conflict(
                "el fichero apareció en disco mientras se guardaba".into(),
            )),
            Err(_) => {
                std::fs::rename(tp, path).map_err(|e| local_err("no se pudo crear el fichero", e))
            }
        }
    })();
    finish_local(r, &tmp_path, data)
}

fn finish_local(
    r: Result<(), SaveError>,
    tmp_path: &Path,
    data: &[u8],
) -> Result<WriteOk, SaveError> {
    let _ = std::fs::remove_file(tmp_path); // tras el reemplazo ya no existe; si falló, no debe quedar
    if r.is_ok() {
        sweep_orphans(tmp_path);
    }
    r.map(|()| WriteOk {
        size: data.len() as u64,
        sha256: sha_hex(data),
    })
}

/// O6 (QA 33): barre los temporales `.<nombre>.agm-<pid>-<n>.tmp` del MISMO nombre que dejó una caída real (el
/// temporal vive hasta el reemplazo). Sin comprobar procesos (Windows): solo los de más de 1 h, que ningún guardado
/// en vuelo puede ser.
fn sweep_orphans(keep: &Path) {
    let (Some(dir), Some(name)) = (
        keep.parent(),
        keep.file_name().map(|n| n.to_string_lossy().into_owned()),
    ) else {
        return;
    };
    let Some(i) = name.rfind(".agm-") else { return };
    let prefix = &name[..i + 5];
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        if n != name
            && n.starts_with(prefix)
            && n.ends_with(".tmp")
            && e.metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|d| d.as_secs() >= 3600)
        {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// Temporal `.<nombre>.agm-<pid>-<n>.tmp` junto al destino (mismo directorio => mismo volumen), con `create_new`.
fn make_temp(target: &Path) -> Result<(PathBuf, std::fs::File), SaveError> {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = target
        .parent()
        .ok_or_else(|| SaveError::Io("el destino no tiene directorio".into()))?;
    let name = target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "x".into());
    let base: String = name
        .chars()
        .take(60)
        .filter(|c| !matches!(c, '/' | '\\' | '\0'))
        .collect();
    for _ in 0..100 {
        let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let p = dir.join(format!(".{base}.agm-{}-{n}.tmp", std::process::id()));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&p)
        {
            Ok(f) => return Ok((p, f)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => {
                return Err(local_err(
                    "no se pudo crear el temporal en el directorio del fichero",
                    e,
                ))
            }
        }
    }
    Err(SaveError::Io(
        "no se pudo elegir un nombre de temporal".into(),
    ))
}

/// Reemplaza `dst` por `tmp` conservando los atributos de `dst`.
#[cfg(windows)]
fn replace_file(tmp: &Path, dst: &Path) -> Result<(), SaveError> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{ReplaceFileW, REPLACE_FILE_FLAGS};
    let wide = |p: &Path| -> Vec<u16> {
        p.as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    };
    let (d, t) = (wide(dst), wide(tmp));
    // Flags 0: si no se pueden trasladar atributos/ACL, falla (el original queda intacto) en vez de perderlos en silencio.
    unsafe {
        ReplaceFileW(
            PCWSTR(d.as_ptr()),
            PCWSTR(t.as_ptr()),
            PCWSTR::null(),
            REPLACE_FILE_FLAGS(0),
            None,
            None,
        )
    }
    .map_err(|e| {
        let code = e.code().0 as u32 & 0xFFFF;
        let m = format!("ReplaceFileW: {e}");
        if code == 5 {
            SaveError::Perm(m) // ERROR_ACCESS_DENIED
        } else {
            SaveError::Io(m)
        }
    })
}

#[cfg(not(windows))]
fn replace_file(tmp: &Path, dst: &Path) -> Result<(), SaveError> {
    std::fs::rename(tmp, dst).map_err(|e| local_err("rename del temporal", e))
}
