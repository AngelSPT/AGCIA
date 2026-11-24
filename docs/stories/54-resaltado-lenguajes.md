# 54 — Resaltado de sintaxis para el máximo de lenguajes
**Objetivo:** Sustituir el volcado por defecto de syntect por `two-face` y completar detección por extensión, nombre y shebang (arregla `.ps1`).
**Cubre:** FR-42.
**Dependencias:** —.
**Paralelizable con:** 53, 55 (cadena X).
**Archivos a tocar:** `crates/agm-core/{Cargo.toml,src/viewer.rs}`, `deny.toml`, `THIRD-PARTY-LICENSES`, tests de `agm-core`
**Alcance — incluye:**
- Comprobar en un test qué sintaxis faltan hoy (`ps1`, `toml`, `ts`, `tsx`, `Dockerfile`, `ini`, `scss`).
- `agm-core/Cargo.toml`: `two-face` con `syntect-onig`; `viewer.rs`: `extra_newlines()`; tabla extensión/nombre/shebang (`psm1`, `psd1`, `zsh`, `conf`, `Dockerfile`, `patch`, `jsx`).
- `deny.toml` y `THIRD-PARTY-LICENSES`; si una gramática no es permisiva, vendorizar una MIT en `assets/syntaxes/`.
- Reglas de scope de PowerShell en `theme_from_tokens` (sin tokens nuevos).
**No incluye:** mediciones de arranque/1 MB (66); wrap (58).

**Riesgos técnicos que Dev y QA deben cubrir**
1. Licencias de las gramáticas incluidas (`cargo deny`).
2. Carga perezosa: nada en el camino de arranque (`preload` tras el primer frame).
3. Líneas > 10 000 caracteres no congelan (`MAX_LINE_CHARS`).

**Criterios de aceptación**
- Given un archivo de ejemplo por cada lenguaje de la lista FR-42, Then produce ≥ 3 clases de token distintas (test automatizado).
- Given un `.ps1`, Then resalta cmdlets, `$x`, cadenas y comentarios (captura en `docs/qa/54/`).
- Given sin gramática, Then texto plano sin error.
- Given todos los colores de token, Then pasan ≥ 4,5:1 en la matriz del tema.
- Given `cargo deny check`, Then pasa con las licencias nuevas.
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y los pares de contraste de `agm-theme` (NFR-8) si se añaden tokens.
- Given que termina cada prueba/compilación en Windows, Then se borran la copia de `scripts/sync-win.sh`, sus `target\`, ejecutables, capturas/logs sueltos y `%TEMP%\agm-*` (CLAUDE.md); tras fusionar se borra el `target/` del worktree WSL.
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas. QA FOCALIZADO (S84): diff + tests de los crates tocados + solo los criterios de riesgo no verificados por Dev; SIN mediciones NFR ni repetir el e2e del Dev (las mide la story 66). QA valida contra el PRD §2c y architecture §10, no solo que funcione.
**Notas de arquitectura:** §10.4 (S103), R26.

## 🔗 Relacionado
[[25-iconos-por-tipo]] · `docs/prd.md` §2c · `docs/architecture.md` §10
