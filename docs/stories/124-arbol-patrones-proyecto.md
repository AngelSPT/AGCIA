# 124 — Árbol: patrones ocultos por proyecto y remates del filtro
**Objetivo:** Además de los patrones globales (`hidden_patterns` en `config.toml`), cada proyecto puede tener los suyos; y remates de UX del filtro de la 114.
**Origen:** condición de QA 114 (docs/qa/114.md): la story 114 pedía patrones «en `config.toml` y por proyecto»; solo hay globales (`filter.rs` usa un `static`).
**Referencias:** PRD FR-89 b; `agm-core/src/settings.rs` (103), `agm-core/src/treefilter.rs`, `agm-ui/src/tree_view/filter.rs`, `settings_view` (104).
**Dependencias:** 103, 104, 114.
**Alcance**
- `config.toml`: `[projects."<ruta canónica>"] hidden_patterns = [...]` (validado campo a campo como en 103; ruta Windows o WSL normalizada); se combinan con los globales. Guardado con `save_settings_with` conservando comentarios.
- Edición: desde el menú contextual del vacío del árbol («Patrones ocultos de este proyecto…») o una sección en Ajustes con el proyecto activo; aplicación inmediata en las vistas de ese proyecto.
- Remates: en el tema Claro, `git.ignored` claramente distinguible del texto normal sin perder 4,5:1 (o atenuado por opacidad); la cabecera muestra «M de N entradas» mientras hay filtro; el diálogo de eliminar una carpeta con contenido filtrado dice «(incluye elementos ocultos por el filtro)».
**Criterios de aceptación**
- Given patrón `*.log` solo en el proyecto A, Then se oculta en A y no en B; tras reiniciar se conserva.
- Given patrón inválido por proyecto, Then aviso (103) sin pánico.
- Given filtro activo, Then cabecera «M de N».
- Capturas en los 3 temas; `scripts/check.sh` verde.
