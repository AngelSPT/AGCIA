# 53 — Iconos de archivo con color por tipo
**Objetivo:** Color por familia y más tipos de icono, resueltos en O(1) por extensión o nombre.
**Cubre:** FR-40.
**Dependencias:** 51 (tokens de tema; solo regiones nuevas).
**Paralelizable con:** 54, 56 (cadena Y).
**Archivos a tocar:** `crates/agm-ui/src/{icons,tree_view,code_view}.rs`, `crates/agm-theme/src/{token,dark,contrast}.rs`
**Alcance — incluye:**
- `icons.rs`: ampliar `Kind` a ≥ 20 (JS, TS, HTML, CSS, YAML, imagen, lockfile, ps1, SQL, C/C++, Go, Java, Docker, texto, `.git`, `node_modules`…) con `match` sobre extensión/nombre exacto.
- Tokens `icon.*` (≈ 12 familias) en `agm-theme` con pares ≥ 3:1 sobre `bg.surface` y `selection`/hover.
- Usarlos en `tree_view.rs` y en la cabecera del visor (`code_view.rs`).
**No incluye:** color git de nombres (62).

**Riesgos técnicos que Dev y QA deben cubrir**
1. Sin regresión de listado con 21 k nodos (sin asignaciones nuevas por fila).
2. Sin Nerd Font el icono no se pinta (comportamiento actual).

**Criterios de aceptación**
- Given ≥ 15 tipos, Then cada uno tiene color distinto y las carpetas se distinguen de los archivos (test de unicidad de color por familia).
- Given la matriz de contraste, Then los pares `icon.*` pasan ≥ 3:1 sobre superficie y fila seleccionada/hover.
- Given `no_literals`, Then pasa.
- Given `icons::kind` sobre 21 k nombres, Then es O(1) por nombre (test de coste sin asignaciones).
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y los pares de contraste de `agm-theme` (NFR-8) si se añaden tokens.
- Given que termina cada prueba/compilación en Windows, Then se borran la copia de `scripts/sync-win.sh`, sus `target\`, ejecutables, capturas/logs sueltos y `%TEMP%\agm-*` (CLAUDE.md); tras fusionar se borra el `target/` del worktree WSL.
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas. QA FOCALIZADO (S84): diff + tests de los crates tocados + solo los criterios de riesgo no verificados por Dev; SIN mediciones NFR ni repetir el e2e del Dev (las mide la story 66). QA valida contra el PRD §2c y architecture §10, no solo que funcione.
**Notas de arquitectura:** §10.4 (S101).

## 🔗 Relacionado
[[25-iconos-por-tipo]] · `docs/prd.md` §2c · `docs/architecture.md` §10
