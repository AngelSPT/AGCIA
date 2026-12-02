# 142 — Marcas de diff en el margen y «Ver cambios»
**Objetivo:** El margen del editor marca líneas añadidas/modificadas/borradas (forma y color de `theme.git`), Alt+F5/Alt+Shift+F5 saltan entre cambios y «Ver cambios» abre el diff unificado de solo lectura.
**Cubre:** FR-98 · architecture §17.
**Referencias:** docs/prd.md §2i; docs/architecture.md §17 (e); `code_view/editing.rs` (`render_edit_body`, margen), `code_view.rs` (`new_static`), `linediff` (139), `git_show` (141), señal en `tree.rs` (≈1669).
**Dependencias:** 136, 139, 141. **Paralelizable con:** 143.
**Archivos a tocar:** `crates/agm-ui/src/code_view.rs`, `crates/agm-ui/src/code_view/{editing,diffmarks}.rs`, `crates/agm-core/src/file_menu.rs` (comandos «Ver cambios», «Siguiente cambio»), `agm-theme` solo si faltan tokens (con contraste).
**No tocar:** `shortcuts.rs`.

**Supuestos**
- La base se pide al abrir, al guardar y con la señal `.git/HEAD|index`; el diff corre en un hilo; sin sondeo.
- Sin marcas y sin error fuera de git o sin git.

**Criterios de aceptación**
- Given editar 3 líneas, añadir 2, borrar 1, Then marcas correctas con glifos distintos.
- Given archivo fuera de git o sin cambios, Then sin marcas ni error.
- Given Alt+F5 / Alt+Shift+F5, Then salta al siguiente/anterior cambio.
- Given «Ver cambios», Then diff unificado con +/− de solo lectura.
- Given reposo, Then no se crea temporizador ni sondeo (revisión de código).
- `scripts/check.sh` verde; tests puros sin gpui donde aplique. QA focalizado (funcional + tests): **sin mediciones de rendimiento** (diferidas al cierre de v1.9, S321).

## 🔗 Relacionado
[[architecture]] §17 · `docs/prd.md` §2i

**Nota de QA 141 (orquestador):** base de HEAD — WSL: `HelperPool::git_show(distro, root_posix, rel_con_/)` (bloqueante, llamar desde hilo de fondo; acotado por timeout). Windows: `agm_git::show_head(root, rel)`. `Ok(d)` con `d.found` ⇒ `d.text` es la base para `agm_core::linediff::hunks` (normaliza CRLF); `!d.found` (sin repo/sin seguimiento/binario/>8 MiB) o `Err` ⇒ sin marcas, sin error visible. Refrescar con la señal de `.git/HEAD|index` existente y al guardar, sin sondeo.
