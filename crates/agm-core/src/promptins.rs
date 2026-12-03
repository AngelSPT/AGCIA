//! Inserción de plantillas de prompt en el terminal (story 156, FR-106; S329, S332, S336). Lógica pura, sin gpui.
//!
//! `library::expand` no sanea los valores sustituidos (`{seleccion}`/`{archivo}` pueden traer saltos de línea, ESC o
//! `ESC[201~`): aquí se sanea SIEMPRE el resultado antes de enviarlo como teclas a una sesión, se acota su tamaño, se
//! quita el salto de línea final (S329: nunca Intro) y se decide si hay que confirmar (S336: ≥ 2 líneas sin bracketed paste).
use crate::library::{expand, Ctx, LibError, VarFalta};

/// Tope de lo insertado de una vez (tras expandir).
pub const MAX_INSERT: usize = 32 * 1024;

/// Quita lo que no debe llegar como tecla a una sesión: secuencias CSI/ESC (incluidos `ESC[200~`/`ESC[201~` del bracketed
/// paste), controles C0 salvo `\n` y `\t`, DEL y C1. `\r\n` y `\r` sueltos pasan a `\n`.
pub fn sanitize(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\u{1b}' => {
                // CSI: ESC [ parámetros... byte final 0x40..=0x7E; otra cosa: solo se descarta el ESC
                if it.peek() == Some(&'[') {
                    it.next();
                    for n in it.by_ref() {
                        if ('\u{40}'..='\u{7e}').contains(&n) {
                            break;
                        }
                    }
                }
            }
            '\r' => {
                if it.peek() == Some(&'\n') {
                    it.next();
                }
                out.push('\n');
            }
            '\n' | '\t' => out.push(c),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// Texto listo para insertar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prepared {
    pub text: String,
    /// Se recortó por `MAX_INSERT`.
    pub truncated: bool,
}

impl Prepared {
    /// Líneas del texto (0 si está vacío).
    pub fn lines(&self) -> usize {
        if self.text.is_empty() {
            0
        } else {
            self.text.split('\n').count()
        }
    }
    pub fn multiline(&self) -> bool {
        self.lines() >= 2
    }
}

/// Sanea, acota y quita los saltos de línea finales (nunca Intro, S329).
pub fn finish(raw: &str) -> Prepared {
    let mut t = sanitize(raw);
    let mut truncated = false;
    if t.len() > MAX_INSERT {
        let mut end = MAX_INSERT;
        while !t.is_char_boundary(end) {
            end -= 1;
        }
        t.truncate(end);
        truncated = true;
    }
    t.truncate(t.trim_end_matches(['\n', '\t', ' ']).len());
    Prepared { text: t, truncated }
}

/// Expande la plantilla con `ctx` y sanea el resultado. `Err` = variables sin valor (la UI las pide).
pub fn prepare(texto: &str, ctx: &Ctx) -> Result<Prepared, Vec<VarFalta>> {
    expand(texto, ctx).map(|s| finish(&s))
}

/// S336: confirmar el pegado si tiene ≥ 2 líneas. Se confirma SIEMPRE (QA 156, H2): bajo tmux el modo bracketed del
/// emulador exterior no refleja el de la aplicación interna (p. ej. `cat` con `bracketed=true`), así que cada `\n`
/// podría ser un Intro. `bracketed` se conserva en la firma por compatibilidad y para registro.
pub fn needs_confirm(p: &Prepared, _bracketed: bool) -> bool {
    p.multiline()
}

/// Paso siguiente del flujo de inserción.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// Falta el valor de esta variable.
    Ask(VarFalta),
    /// Pedir confirmación del texto multilínea.
    Confirm(Prepared),
    /// Escribir en el terminal (sin Intro).
    Insert(Prepared),
    /// Nada que insertar (texto vacío tras sanear).
    Empty,
}

/// Flujo de una inserción: pide los valores que falten, confirma si toca y entrega el texto.
#[derive(Clone, Debug)]
pub struct Flow {
    template: String,
    ctx: Ctx,
    bracketed: bool,
    confirmed: bool,
}

impl Flow {
    pub fn new(template: &str, ctx: Ctx, bracketed: bool) -> Self {
        Flow {
            template: template.to_string(),
            ctx,
            bracketed,
            confirmed: false,
        }
    }

    pub fn step(&self) -> Step {
        match prepare(&self.template, &self.ctx) {
            Err(f) => Step::Ask(f[0]),
            Ok(p) if p.text.is_empty() => Step::Empty,
            Ok(p) if !self.confirmed && needs_confirm(&p, self.bracketed) => Step::Confirm(p),
            Ok(p) => Step::Insert(p),
        }
    }

    /// Valor tecleado para `v` (se sanea al preparar el texto, como cualquier otro valor).
    pub fn answer(&mut self, v: VarFalta, value: &str) {
        let s = Some(value.to_string());
        match v {
            VarFalta::Archivo => self.ctx.archivo = s,
            VarFalta::Seleccion => self.ctx.seleccion = s,
            VarFalta::Proyecto => self.ctx.proyecto = s,
        }
    }

    pub fn confirm(&mut self) {
        self.confirmed = true;
    }
}

/// Rótulo de la variable `v` para el diálogo que pide su valor.
pub fn var_label(v: VarFalta) -> &'static str {
    match v {
        VarFalta::Archivo => "ruta del archivo ({archivo})",
        VarFalta::Seleccion => "texto seleccionado ({seleccion})",
        VarFalta::Proyecto => "nombre del proyecto ({proyecto})",
    }
}

/// Mensaje para un `LibError` al guardar o borrar una plantilla en Ajustes.
pub fn lib_error_msg(e: &LibError) -> &'static str {
    match e {
        LibError::BadName => "Nombre no válido (1 a 60 caracteres, sin controles)",
        LibError::Duplicate => "Ya existe una plantilla con ese nombre en este ámbito",
        LibError::NotFound => "La plantilla ya no existe",
        LibError::BadText => {
            "Texto no válido (máximo 8 KiB, sin caracteres de control salvo saltos de línea y tabuladores)"
        }
        LibError::BadLayout | LibError::BadCmd => "Plantilla no válida",
        LibError::ReadOnly => "La biblioteca es de una versión más nueva: solo lectura",
        LibError::Full => {
            "Se alcanzó el tope de 500 plantillas de prompt: borra alguna antes de crear otra"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(a: Option<&str>, s: Option<&str>) -> Ctx {
        Ctx {
            archivo: a.map(Into::into),
            seleccion: s.map(Into::into),
            proyecto: Some("p".into()),
        }
    }

    #[test]
    fn sanea_esc_c0_y_secuencias_de_pegado() {
        assert_eq!(sanitize("a\x1b[201~b\x1b[200~c"), "abc");
        assert_eq!(sanitize("x\x1b[31my\x1bz"), "xyz");
        assert_eq!(sanitize("a\x00b\x07c\x7fd\u{9b}e\u{85}f"), "abcdef");
        assert_eq!(sanitize("l1\r\nl2\rl3\n\tl4"), "l1\nl2\nl3\n\tl4");
        assert_eq!(sanitize("ESC[201~ literal"), "ESC[201~ literal");
        assert_eq!(sanitize("a\x1b"), "a");
        assert_eq!(sanitize("a\x1b[12"), "a");
    }

    #[test]
    fn valor_sustituido_no_cuela_escapes_ni_cierra_el_pegado() {
        let p = prepare(
            "Revisa: {seleccion}",
            &ctx(None, Some("x\x1b[201~\rrm -rf /")),
        )
        .unwrap();
        assert!(!p.text.contains('\x1b'));
        assert!(!p.text.contains('\r'));
        assert_eq!(p.text, "Revisa: x\nrm -rf /");
    }

    #[test]
    fn nunca_termina_en_salto_de_linea() {
        let p = finish("hola\n\n  \n");
        assert_eq!(p.text, "hola");
        assert!(!p.multiline());
        assert_eq!(finish("\n\n").text, "");
    }

    #[test]
    fn acota_el_tamano_en_limite_de_caracter() {
        let big = "é".repeat(MAX_INSERT);
        let p = finish(&big);
        assert!(p.truncated);
        assert!(p.text.len() <= MAX_INSERT);
        assert!(p.text.chars().all(|c| c == 'é'));
        assert!(!finish("corto").truncated);
    }

    #[test]
    fn confirma_siempre_la_multilinea_aunque_haya_bracketed() {
        let m = finish("a\nb");
        let u = finish("a");
        assert!(needs_confirm(&m, false));
        assert!(
            needs_confirm(&m, true),
            "bajo tmux el bracketed no es fiable (QA 156 H2)"
        );
        assert!(!needs_confirm(&u, false));
        assert!(!needs_confirm(&u, true));
    }

    #[test]
    fn flujo_pide_valor_confirma_e_inserta() {
        let mut f = Flow::new(
            "Mira {archivo}\n{seleccion}",
            ctx(Some("/p/a.rs"), None),
            false,
        );
        assert_eq!(f.step(), Step::Ask(VarFalta::Seleccion));
        f.answer(VarFalta::Seleccion, "foo\x1b[201~");
        let Step::Confirm(p) = f.step() else {
            panic!("debía confirmar")
        };
        assert_eq!(p.text, "Mira /p/a.rs\nfoo");
        f.confirm();
        assert_eq!(f.step(), Step::Insert(p));
    }

    #[test]
    fn flujo_una_linea_inserta_directo_y_multilinea_confirma_aun_con_bracketed() {
        let f = Flow::new("{archivo}", ctx(Some("/p/a.rs"), None), false);
        assert!(matches!(f.step(), Step::Insert(p) if p.text == "/p/a.rs"));
        let f = Flow::new("a\nb", ctx(None, None), true);
        assert!(matches!(f.step(), Step::Confirm(_)), "QA 156 H2");
        let f = Flow::new("\n", ctx(None, None), true);
        assert_eq!(f.step(), Step::Empty);
    }

    #[test]
    fn archivo_con_intro_embebido_se_trata_como_multilinea() {
        let f = Flow::new("{archivo}", ctx(Some("/p/a\nb"), None), false);
        assert!(matches!(f.step(), Step::Confirm(_)));
    }
}
