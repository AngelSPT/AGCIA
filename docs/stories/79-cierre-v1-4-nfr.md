# 79 — Cierre de v1.4: NFR y checklist manual
**Objetivo:** Única story con mediciones de v1.4: no regresión frente a v1.3, selección y lotes sin coste en reposo ni bloqueo del hilo de UI, manual y registro de atajos completos, y checklist manual del usuario.
**Cubre:** FR-64 (y FR-58…63).
**Referencias:** architecture §12.6, R42–R44; S84, S176.
**Dependencias:** 76, 77, 78.
**Paralelizable con:** — (ola 3).
**Archivos a tocar:** `bench/*` (script de selección/lotes nuevo), `docs/v1-4-resultados.md` (nuevo), `docs/manual-usuario.md`, `crates/agm-core/src/shortcuts.rs` (solo atajos faltantes), `PROJECT-STATE.md`, `docs/stories/README.md`.
**Alcance — incluye:**
- NFR-1/2/4/6/7/10 con el harness de `bench/` frente a `docs/v1-3-resultados.md` (binarios base v1.3/nuevo v1.4 alternados, ventana activa).
- Idle de 5 min con 6 terminales y el árbol con 1 000 elementos seleccionados: CPU < 1 % y wakeups ≈ v1.3 (0 nuevos por la selección, S176).
- Ctrl+A, Mayús+clic de extremo a extremo y limpiar con 5 000 filas visibles y con un árbol de 50 000 filas: trabajo por frame < 50 ms, sin parpadeo (si Ctrl+A en 50 000 pasa de 50 ms, abrir story para la variante `All{except}` de R44; no se implementa aquí). Entrada y scroll fluidos.
- Borrar y mover 2 000 archivos con la UI respondiendo (operación en el hilo de `OpsRunner`, progreso y cancelación); NFR-5 (salida masiva) sin regresión con el árbol con selección.
- Manual (`docs/manual-usuario.md`): selección y atajos nuevos, menú y arrastre de lote, límites (256 rutas, Explorador); revisar `agm-core::shortcuts` para que coincida con el manual (test de sincronía en verde).
- `docs/v1-4-resultados.md`: tabla v1.3 vs v1.4, estado de cada AC de FR-58…64 con evidencia o «manual pendiente», deuda residual y checklist manual del usuario (Ctrl+clic y Mayús+clic con ratón real; Ctrl+A y Esc con foco en árbol/terminal/editor; arrastre de lote sin mover y soltado fuera; mover/copiar/cortar/borrar en lote WSL y Windows y entre proyectos; menú de lote; arrastre a terminal WSL y a Explorador con 1, 5 y 200; borrado externo y colapso con selección; error parcial con un archivo bloqueado; cancelar a mitad).
- Actualizar `PROJECT-STATE.md` y deuda residual en `docs/stories/README.md`.
**No incluye:** funcionalidad nueva (los defectos encontrados vuelven como story).

**Riesgos técnicos que Dev y QA deben cubrir**
1. Medir con base/nuevo alternados; frío real solo si el usuario lo permite.
2. Coste de Ctrl+A/Mayús+clic en 50 000 filas (R44) y wakeups en reposo (**Windows real**).
3. Limpieza de residuos de Windows tras cada medición y de los 2 000 archivos de prueba (CLAUDE.md).

**Criterios de aceptación**
- Given los benchmarks, Then NFR-1 < 300 ms, NFR-2 < 10 ms, NFR-6 < 1 %, NFR-7 < 2 s y NFR-4 < 150 MB con 10 terminales (o «Marginal»), sin empeorar > 10 % ni > 10 MB frente a v1.3 (FR-64).
- Given idle de 5 min con una selección de 1 000 elementos, Then 0 wakeups nuevos y CPU < 1 % (FR-64 AC).
- Given 5 000 filas visibles o un árbol de 50 000, Then Ctrl+A, Mayús+clic y limpiar quedan < 50 ms de trabajo por frame (FR-64; R44), con cifras en `docs/v1-4-resultados.md`.
- Given borrar y mover 2 000 archivos, Then la UI responde (entrada y scroll fluidos), con progreso y cancelación (FR-64 AC).
- Given el manual y `agm-core::shortcuts`, Then el manual documenta selección y atajos nuevos y el test de sincronía pasa (FR-64; S129).
- Given `docs/v1-4-resultados.md`, Then cada AC de FR-58…64 aparece con evidencia o «manual pendiente» y contiene el checklist manual del usuario.
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y los pares de contraste de `agm-theme` (NFR-8). NUNCA `cargo fmt`.
- Given que termina cada prueba/compilación en Windows, Then se borran la copia de `scripts/sync-win.sh`, sus `target\`, ejecutables, capturas/logs/JSON sueltos, `%TEMP%\agm-*` y los archivos de prueba (CLAUDE.md); tras fusionar se borra el `target/` del worktree WSL.
**Pruebas:** mediciones NFR en Windows real; unitarias solo si se añade algún atajo. QA FOCALIZADO ≤ 40 min (S84): diff + documentos + solo los criterios de riesgo no verificados por Dev; SIN repetir las mediciones (las hace esta story). QA valida contra PRD §2e y architecture §12, no solo que funcione.
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas.
**Notas de arquitectura:** §12.6, R42–R44.

## 🔗 Relacionado
[[75-cierre-v1-3-nfr]] · [[76-seleccion-modelo-y-gestos]] · [[77-lotes-motor-y-planes]] · [[78-lotes-ui-menu-arrastre]] · `docs/prd.md` §2e · `docs/architecture.md` §12
