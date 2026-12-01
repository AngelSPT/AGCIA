# 139 — Núcleo de diff de líneas
**Objetivo:** Módulo puro `agm_core::linediff`: hunks añadido/modificado/borrado entre la base de `HEAD` y el texto actual, y diff unificado.
**Cubre:** FR-98 (S231, S315) · architecture §17.
**Referencias:** docs/prd.md §2i; docs/architecture.md §17 (e); alta de `similar` 2 en `agm-core`.
**Dependencias:** —. **Paralelizable con:** 138.
**Archivos a tocar:** `crates/agm-core/src/linediff.rs` (nuevo), `lib.rs`, `crates/agm-core/Cargo.toml`, `deny.toml` si hace falta.
**No tocar:** `agm-ui`, `agm-helper`.

**Supuestos**
- Deadline de 250 ms: superado ⇒ `None` (sin marcas) en vez de bloquear.
- `Hunk{kind,new_range,old_lines}`; `unified(path,base,actual)` con contexto de 3 líneas.

**Criterios de aceptación**
- Given 3 líneas editadas, 2 añadidas y 1 borrada, Then los hunks y su tipo son correctos.
- Given textos iguales o base vacía (archivo nuevo), Then sin hunks / todo añadido.
- Given `unified`, Then formato `@@ -a,b +c,d @@` con +/− correcto.
- `cargo deny check` verde con `similar` (R98).
- `scripts/check.sh` verde; tests puros sin gpui donde aplique. QA focalizado (funcional + tests): **sin mediciones de rendimiento** (diferidas al cierre de v1.9, S321).

## 🔗 Relacionado
[[architecture]] §17 · `docs/prd.md` §2i
