# 140 — Panel «Buscar» (Ctrl+Shift+F)
**Objetivo:** Vista única «Buscar» con texto, opciones, filtros incluir/excluir y lista agrupada por archivo; clic/Intro abre el archivo en línea:col y marca la coincidencia; cancelable y con avisos.
**Cubre:** FR-96 · architecture §17.
**Referencias:** docs/prd.md §2i; docs/architecture.md §17 (c); `settings_view/` (patrón de vista única), `tabs/*`, `open_from_link`; stories 137, 138.
**Dependencias:** 126, 137, 138. **Paralelizable con:** 141.
**Archivos a tocar:** `crates/agm-ui/src/search_view/` (nuevo), `crates/agm-ui/src/tabs/{menus,usage_manual,tree_editor}.rs` o el módulo equivalente, `crates/agm-core/src/file_menu.rs` (comando «Buscar en el proyecto»).
**No tocar:** `code_view*`, `shortcuts.rs`.

**Supuestos**
- Ctrl+Shift+F (OutsideTerminal) abre/enfoca el panel; Intro lanza, Esc cancela/cierra.
- Aviso accionable sin `rg`/sin feature; indicación del tope de 5 000.

**Criterios de aceptación**
- Given una búsqueda, Then resultados agrupados por archivo con línea y fragmento, los primeros en streaming.
- Given clic en un resultado, Then abre en `línea:col` (FR-67).
- Given cancelar, Then la lista conserva lo recibido y se detiene.
- Given `node_modules`/`target`, Then no aparecen por defecto.
- Given reemplazo global, Then no existe (fuera de alcance).
- `scripts/check.sh` verde; tests puros sin gpui donde aplique. QA focalizado (funcional + tests): **sin mediciones de rendimiento** (diferidas al cierre de v1.9, S321).

## 🔗 Relacionado
[[architecture]] §17 · `docs/prd.md` §2i

**Nota de QA 137 (orquestador):** consumo de resultados — WSL: `HelperPool::search(distro, root_posix, &SearchQuery, tx) -> RemoteSearch` (mantenerlo vivo; soltarlo cancela); Windows: `gsearch::LocalSearch::start(root, &query, tx)`. Ambos emiten `SearchEvent` (aplicar a `SearchResults`) y terminan siempre con `Done(SearchEnd{truncated,cancelled,engine})` o `Error(SearchError)`; `NeedsHelperUpdate` → aviso accionable. Si el helper se cuelga sin morir no llega cierre: añadir temporizador de seguridad en la UI.
