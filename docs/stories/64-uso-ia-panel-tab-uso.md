# 64 — Panel «Uso de IA»: vista y tab «Uso de IA»
**Objetivo:** Vista especial en el área principal con selector de rango, KPIs, gráficos, mapa de calor y tablas.
**Cubre:** FR-46 (tab Uso).
**Dependencias:** 63, 51, 62 (tokens y botones; tabs.rs).
**Paralelizable con:** 65 no; cadena Y.
**Archivos a tocar:** `crates/agm-ui/src/{usage_view(nuevo),tabs,lib}.rs`, `crates/agm-core/src/state.rs`, `crates/agm-theme/src/*`
**Alcance — incluye:**
- `usage_view.rs` + `usage_active` en el `body` de `tabs.rs`; menú y atajo (`Ctrl+Alt+U`, verificar libre), Esc vuelve; estado `{tab, range}` aditivo en `State`.
- Selector 7/30/90/Todo; 4 KPIs con delta frente al periodo anterior (S121) y mini-barras; tokens por día; mapa de calor día×hora; tabla de modelos con proporción por proveedor; tabla de agentes clicable (filtro, segundo clic/Esc limpia). Todo con tokens (`usage.*` en `agm-theme` con pares).
-  Progreso visible en la primera indexación; sin lecturas con el panel cerrado.
**No incluye:** tab «Trabajo» (65).

**Riesgos técnicos que Dev y QA deben cubrir**
1. Ni un wakeup con el panel cerrado.
2. Refresco: solo abierto y visible (S108).

**Criterios de aceptación**
- Given el fixture de la 63, Then las tarjetas y gráficos muestran las cifras esperadas (test de modelo de vista).
- Given caché caliente, Then abre en < 1 s (la medición con 1 GB es de la 66).
- Given clic en un agente, Then filtra KPIs, gráficos y tabla; segundo clic o Esc limpia.
- Given sin Codex/Gemini, Then sin errores.
- Given `no_literals` y contraste, Then pasan.
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y los pares de contraste de `agm-theme` (NFR-8) si se añaden tokens.
- Given que termina cada prueba/compilación en Windows, Then se borran la copia de `scripts/sync-win.sh`, sus `target\`, ejecutables, capturas/logs sueltos y `%TEMP%\agm-*` (CLAUDE.md); tras fusionar se borra el `target/` del worktree WSL.
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas. QA FOCALIZADO (S84): diff + tests de los crates tocados + solo los criterios de riesgo no verificados por Dev; SIN mediciones NFR ni repetir el e2e del Dev (las mide la story 66). QA valida contra el PRD §2c y architecture §10, no solo que funcione.
**Notas de arquitectura:** §10.5b (S107, S108); referencia `docs/ref/uso-ia-referencia.jpg`.

## 🔗 Relacionado
[[63-uso-ia-helper-y-cache]] · `docs/prd.md` §2c · `docs/architecture.md` §10

## Añadido por el orquestador (recomendaciones de QA 63, docs/qa/63.md)
- «Tiempo de agente»: cifra grande = `agent_ms`; subtítulo siempre «<wall_ms> reales · máx. N en paralelo» (no se lee como reloj).
- No podar transcripts borrados (la caché es el único historial para «Todo»/90 días).
- Tarjeta de tareas con `tasks`; `sessions` (máx. 2000, `sessions_truncated`) solo para listas. Delta = segunda petición con la ventana anterior.
- Errores: `cancelled` = cierre normal; `Unsupported` = estado «helper antiguo» con acción/indicación de reinstalar (`scripts/install-helper.sh`).
