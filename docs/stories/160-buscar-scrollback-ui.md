# 160 — Buscar en el historial del terminal: banda y resaltado
**Objetivo:** Banda de búsqueda en el panel de terminal (`Ctrl+Shift+F` con foco en terminal), resaltado de coincidencias sobre las filas visibles, siguiente/anterior y salto en el modo copia de tmux; `Esc` vuelve al fondo.
**Cubre:** FR-109 (S334) · architecture §18.
**Referencias:** docs/architecture.md §18.2; `agm-ui/src/term_view/{mod.rs,paint.rs,bar.rs,input.rs}`; `code_view/findbar.rs` (patrón de banda); stories 148, 158, 159.
**Dependencias:** 148, 158, 159. **Paralelizable con:** 164.
**Archivos a tocar:** `crates/agm-ui/src/term_view/*`.
**No tocar:** `shortcuts.rs`; `tabs/*`; `outside.search_project` (sigue fuera del terminal, AC4).

**Supuestos**
- Entrar en el modo copia con `TmuxOp::Goto`; `Esc` = `TmuxOp::Cancel` y devuelve el foco al terminal (FR-77); Enter/Mayús+Enter dentro de la banda.
- Todo en segundo plano (hilo de UI libre); el resalte se pinta como la selección con tokens de tema; ningún texto del scrollback se registra en logs.

**Criterios de aceptación**
- Given una cadena escrita hace 10 000 líneas, Then se encuentra y el panel se desplaza a ella resaltada (AC1).
- Given `Esc`, Then vuelve al fondo y se puede teclear (AC3); con el foco fuera del terminal `Ctrl+Shift+F` abre la búsqueda global (AC4).
- Given sin coincidencias, Then la banda lo indica (AC5); la UI no se bloquea mientras busca (AC2; la medida < 300 ms es de la 170).
- Given los 3 temas, Then el resaltado cumple NFR-8/9.
- `scripts/check.sh` verde; tests puros sin gpui donde aplique. QA focalizado (funcional + tests): **sin mediciones de rendimiento** (solo la 170, S340).

## 🔗 Relacionado
[[architecture]] §18 · `docs/prd.md` §2j

> Nota del orquestador (QA 150): `CaptureMatch.col/len` están en caracteres Unicode, no en celdas de terminal; si se resalta por celdas (CJK/emoji), convertir.

> Nota del orquestador (QA 159): `SearchModel::query_trimmed()` indica que la consulta se recortó (controles / >256 bytes): mostrar aviso. `SearchModel::retry(now)` reintenta la misma consulta tras un fallo (ligarlo a Intro). El modelo hace debounce y reintentos: la UI solo programa un despertar puntual con `next_wake()` (None en reposo).
