# 155 — Biblioteca de plantillas de prompt y de layout (modelo y almacén)
**Objetivo:** Módulo puro `agm_core::library` con el almacén `library.json` (plantillas de prompt y de layout, globales y por proyecto), validación y expansión de variables.
**Cubre:** FR-106, FR-111 (S331–S333) · architecture §18.
**Referencias:** docs/architecture.md §18.2; `agm-core/src/folders.rs` (`FolderStore`: hilo escritor, versión mayor ⇒ solo lectura); `settings.rs` (`project_key`); `layout.rs` (`Layout::export/import`, `MAX_PANES`); `state.rs` (`LayoutState`).
**Dependencias:** —. **Paralelizable con:** 150.
**Archivos a tocar:** `crates/agm-core/src/{library.rs,lib.rs}`.
**No tocar:** UI; `state.json` (la biblioteca es un archivo aparte).

**Supuestos**
- S331: `library.json` `{version, prompts:[{name,text,project?}], layouts:[{name,project?,layout:LayoutState,cmds:{pane_id:String}}]}`; nombres únicos por ámbito (global/proyecto), 1–60 car. sin controles; texto ≤ 8 KiB; archivo corrupto ⇒ vacío con aviso y copia `.bad`.
- S332: variables `{archivo}`, `{seleccion}`, `{proyecto}`; `{{`/`}}` = llaves literales; `expand(texto, ctx) -> Result<String, Vec<VarFalta>>` (una variable sin valor se pide al usuario).
- S333: comando inicial por panel ≤ 200 car., sin controles; solo en paneles `bash`; `Layout::import` valida estructura y `MAX_PANES` antes de aceptar la plantilla.

**Criterios de aceptación**
- Given crear, editar, borrar y reiniciar, Then las plantillas persisten (AC1 FR-106); un nombre duplicado en el mismo ámbito se rechaza (AC5).
- Given `{archivo}` sin archivo abierto, Then `expand` devuelve la lista de variables que faltan; con `{{x}}` produce `{x}` literal.
- Given un layout 2×1 con 3 paneles, Then export/import conserva estructura y proporciones (AC1 FR-111) y una plantilla con > 32 paneles se rechaza.
- Given `library.json` de versión mayor, Then se lee sin escribirse; si está corrupto, vacío con aviso (AC4 FR-111 persistencia).
- `scripts/check.sh` verde; tests puros sin gpui donde aplique. QA focalizado (funcional + tests): **sin mediciones de rendimiento** (solo la 170, S340).

## 🔗 Relacionado
[[architecture]] §18 · `docs/prd.md` §2j
