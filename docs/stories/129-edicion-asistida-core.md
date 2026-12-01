# 129 — Núcleo de edición asistida
**Objetivo:** Módulo puro `agm_core::assist` que, dado texto y selecciones, devuelve un `Plan{edits, sel_after}` para Intro con autoindentado, comentar/descomentar, duplicar y mover líneas, y pares de cierre.
**Cubre:** FR-100 (S233, S319) · architecture §17.
**Referencias:** docs/prd.md §2i; docs/architecture.md §17 (g); `crates/agm-core/src/editor.rs` (tras la 127).
**Dependencias:** 127. **Paralelizable con:** 128.
**Archivos a tocar:** `crates/agm-core/src/assist.rs` (nuevo), `lib.rs`.
**No tocar:** `agm-ui`.

**Supuestos**
- `Lang::from_ext` con tabla fija; sin lenguaje: comentar devuelve `None` (la UI avisa).
- Detecta sangría dominante (tab o N espacios) del archivo; trabaja con `\n` (el `Document` ya normaliza) pero se prueba también con texto de origen CRLF.

**Criterios de aceptación**
- Given `fn a() {` + Intro, Then +1 nivel de sangría y `}` siguiente cierra al nivel anterior.
- Given 3 líneas mezcladas (comentadas y no), Then comentar comenta todas y de nuevo descomenta.
- Given `(`, Then inserta `()` con el cursor dentro; `)` sobrescribe; Backspace en par vacío borra ambos; comillas no emparejan tras una letra.
- Given duplicar/mover líneas en límites del archivo, Then sin pánico y sin cambios si no cabe.
- Given varias selecciones, Then el `Plan` las cubre todas (base de FR-101).
- `scripts/check.sh` verde; tests puros sin gpui donde aplique. QA focalizado (funcional + tests): **sin mediciones de rendimiento** (diferidas al cierre de v1.9, S321).

## 🔗 Relacionado
[[architecture]] §17 · `docs/prd.md` §2i
