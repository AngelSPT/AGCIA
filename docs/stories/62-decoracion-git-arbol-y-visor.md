# 62 — Decoración git en árbol y cabecera del visor
**Objetivo:** Color y letra git estilo VS Code en filas del árbol y en la cabecera del archivo abierto, sin sondeo nuevo.
**Cubre:** FR-48.
**Dependencias:** 53 (tokens/iconos), 55 (cabecera del visor).
**Paralelizable con:** 61 (cadena Y).
**Archivos a tocar:** `crates/agm-core/src/gitmarks.rs`, `crates/agm-proto/src/lib.rs`, `crates/agm-helper/src/gitagents.rs`, `crates/agm-git/src/lib.rs`, `crates/agm-ui/src/{tree_view,code_view}.rs`, `crates/agm-theme/src/*`
**Alcance — incluye:**
- `gitmarks.rs`: ampliar `Mark` (C/D/M/R/U-A/ignorado/Inside) con prioridad S125 y `mark_for(x,y)` puro con tabla porcelain v2; glifos U/A/M/D/R/C.
- `agm-proto`/helper/`agm-git`: campo aditivo `ignored_dirs` en `GIT_INFO` (`serde(default)`, sin subir `PROTO_VERSION`); helper viejo ⇒ sin atenuado.
- Tokens `git.*` en `agm-theme` con pares ≥ 4,5:1 sobre `bg.surface` y `selection`/hover.
- `tree_view.rs`: nombre+letra en color git, carpetas heredan (sin letra, punto atenuado), icono intacto; `code_view.rs`: color+letra del archivo en la cabecera, actualizados por el evento existente de git.
**No incluye:** staged vs unstaged; recorrer carpetas ignoradas.

**Riesgos técnicos que Dev y QA deben cubrir**
1. Latencia de refresco ≤ 1 s al guardar/`git checkout` (R30; Windows real).
2. Truncado a 2000 rutas (heredado de la story 32).
3. Proyecto sin `.git`: sin decoración ni error.

**Criterios de aceptación**
- Given un repo con nuevo, modificado, borrado, renombrado, conflicto e ignorado, Then el mapa estado→decoración es correcto (test) y la captura está en `docs/qa/62/`.
- Given una carpeta con un hijo modificado, Then hereda el color; sin cambios, no.
- Given abrir un archivo modificado, Then la cabecera muestra su color y letra; guardar uno limpio lo pasa a M y `git checkout` lo limpia, ambos < 1 s sin recargar.
- Given un proyecto sin `.git`, Then no hay letras, colores ni error.
- Given la matriz de contraste, Then pasan los pares `git.*` y `no_literals`; FR-40 no regresiona.
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y los pares de contraste de `agm-theme` (NFR-8) si se añaden tokens.
- Given que termina cada prueba/compilación en Windows, Then se borran la copia de `scripts/sync-win.sh`, sus `target\`, ejecutables, capturas/logs sueltos y `%TEMP%\agm-*` (CLAUDE.md); tras fusionar se borra el `target/` del worktree WSL.
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas. QA FOCALIZADO (S84): diff + tests de los crates tocados + solo los criterios de riesgo no verificados por Dev; SIN mediciones NFR ni repetir el e2e del Dev (las mide la story 66). QA valida contra el PRD §2c y architecture §10, no solo que funcione.
**Notas de arquitectura:** §10.5b (S106), R30.

## 🔗 Relacionado
[[32-git-marcas-y-resumen]] · `docs/prd.md` §2c · `docs/architecture.md` §10
