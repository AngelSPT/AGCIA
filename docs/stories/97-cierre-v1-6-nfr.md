# 97 — Cierre v1.6: mediciones NFR, deuda y checklist manual vivo
**Objetivo:** Única story con mediciones (S84): reinstalar el helper actual y comprobar FR-71…79 con cifras frente a v1.5; cerrar la deuda abierta; crear el checklist manual único y dejar los README al día.
**Cubre:** FR-80 (y FR-71…79) · S212.
**Referencias:** architecture §14.2 (FR-80); R64, R67.
**Dependencias:** 84–95 (y 96 si se abrió)
**Paralelizable con:** —
**Archivos a tocar (97):** `docs/v1-6-resultados.md`, `docs/checklist-manual.md` (nuevo), `docs/stories/README.md`, `bench/`, `docs/manual-usuario.md` si procede, `C:\Users\angel\dev\agm-qa03` (carpeta vacía).
**No tocar:** código de producto (solo se revierte una constante, p. ej. `START_POOL`, si la medición lo exige).
**Alcance — incluye:**
- ANTES de medir: reinstalar el helper con `scripts/install-helper.sh` (B3) y comprobar versión y feature `tree_depth` (S212).
- NFR-1/2/4/5/6/7/10 con n=10 frente a `docs/v1-5-resultados.md`: «Pasa» o no peor; NFR-2 y NFR-3 con binario `test-hooks`, el resto con release puro; verificar que el release no contiene símbolos de bench (R67).
- Cifras de FR-71…74: frame < 16 ms con `wsl.exe` lento; árbol 50 000 entradas con evento aislado < 20 ms; RAM por panel con tmux (baja ≥ equivalente a 10 000 líneas); CPU con 6 terminales con salida ≤ D1 v1.3 − 5 pt; lock de `paint` < 1 ms p99 (contador de la 91); `cat` de 100 MB p99 < 16,7 ms; NFR-7 con `START_POOL` 4 frente a 10; tamaño/arranque con LTO.
- Idle 5 min con 6 `claude`: 0 wakeups extra. Deuda: D1 v1.5 NFR-2 +0,24 ms (bisecar 80–82), E3/E4 v1.4 (parón al mover 2 000 en Windows; papelera 2 000), D3 v1.3 (RAM tras cerrar imagen), NFR-4 ~197 MB (Marginal): cada una cerrada o justificada en `docs/v1-6-resultados.md`.
- `docs/checklist-manual.md` único y vivo (DPI ≠ 100 %, arranque en frío, clic en toast, OLE, teclado físico) que sustituye a repetirlo por versión; `docs/stories/README.md` sin «pendiente» para entregadas; eliminar `C:\Users\angel\dev\agm-qa03`.
**No incluye:** funcionalidad nueva; limpieza masiva de worktrees (tarea del orquestador, con permiso del usuario).

**Riesgos técnicos que Dev y QA deben cubrir**
1. Medir con el helper antiguo invalida la comparación (B3): la reinstalación es el primer paso y se registra.
2. Ruido de host en NFR-2 (±0,7 ms): n=10 y mediana; no atribuir deriva del host a una story sin bisecar.
3. Un Windows con 200 GB llenos por `target\` (CLAUDE.md): una sola copia de compilación viva y borrada al terminar.

**Criterios de aceptación**
- Given el helper reinstalado, Then `docs/v1-6-resultados.md` registra su versión y la feature `tree_depth` antes de cualquier cifra (FR-80).
- Given NFR-1/2/4/5/6/7/10, Then cada uno en «Pasa» o no peor que v1.5 con n=10 y los objetivos de FR-71…74 verificados con cifras (FR-80 AC).
- Given 5 min de reposo con 6 `claude`, Then 0 wakeups extra (FR-80 AC).
- Given cada deuda abierta (D1 v1.5, E3/E4 v1.4, D3 v1.3, NFR-4), Then queda marcada cerrada o justificada.
- Given `docs/checklist-manual.md` y el README de stories, Then existen y no hay «pendiente» en entregadas; `agm-qa03` no existe.
- Given `scripts/check.sh`, Then sale 0 (fmt, clippy `-D warnings`, tests de todos los crates incl. `agm-ui`/`agm-app`, `cargo deny`, `no_literals`, contraste, build release; desde la 84). NUNCA `cargo fmt` fuera de la 84.
- Given que termina la prueba en Windows, Then se borran la copia de `scripts/sync-win.sh`, su `target\`, ejecutables y temporales (CLAUDE.md); tras fusionar se borra el `target/` del worktree.
**Pruebas:** arneses de `bench/` (`startup.ps1`, `idle.ps1`, `ram.ps1`, `mvp.ps1`, throughput) y los contadores `test-hooks`; checklist manual para el usuario. QA FOCALIZADO ≤ 40 min (S84): revisa el informe y repite solo lo discutible. QA valida contra PRD §2g y architecture §14. QA FOCALIZADO ≤ 40 min (S84): diff + documentos + solo los criterios de riesgo no verificados por Dev; SIN mediciones de rendimiento (solo la 97). QA valida contra PRD §2g y architecture §14.
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas.
**Notas de arquitectura:** §14.2 FR-80, R64, R67.

## 🔗 Relacionado
[[83-cierre-v1-5-nfr]] · [[84-check-fmt-lints]] · [[95-arranque-escalonado]] · `docs/prd.md` §2g · `docs/architecture.md` §14
