# 66 — Cierre de v1.2: NFR y checklist manual
**Objetivo:** Única story con mediciones: NFR y no regresión de v1.2 y checklist manual.
**Cubre:** FR-45 (y FR-36…50).
**Dependencias:** 51–65, 67 y 68.
**Paralelizable con:** —.
**Archivos a tocar:** `bench/*`, `docs/v1-2-resultados.md`, `PROJECT-STATE.md`, `docs/stories/README.md`
**Alcance — incluye:**
- NFR-1/2/4/6/7/10 con el harness de `bench/` frente a `docs/v1-1-resultados.md` (binarios base/nuevo alternados, ventana activa); resaltado y wrap con 1 MB; 50 ciclos maximizar/restaurar (RAM); apertura del panel de uso con ≥ 1 GB de transcripts y coste en reposo con el panel cerrado; refresco de decoración git en repo de 21 k.
- `bench/noconsole.ps1` final.
- `docs/v1-2-resultados.md`: tabla v1.1 vs v1.2, estado de cada AC de FR-36…50 y checklist manual del usuario (IBeam, pegar recorte, divisor, colores, arrastrar a terminal, colores git, panel de uso, menú Ayuda y manual de usuario, recarga de un archivo cambiado por otro programa).
- Actualizar `PROJECT-STATE.md` y deuda residual en `docs/stories/README.md`.
**No incluye:** funcionalidad nueva (los defectos encontrados vuelven como story).

**Riesgos técnicos que Dev y QA deben cubrir**
1. Medir con base/nuevo alternados; frío real solo si el usuario lo permite.
2. Limpieza de residuos de Windows tras cada medición (CLAUDE.md).

**Criterios de aceptación**
- Given los benchmarks, Then NFR-1 < 300 ms, NFR-2 < 10 ms, NFR-6 < 1 %, NFR-7 < 2 s y NFR-4 < 150 MB con 10 terminales (o «Marginal»), sin empeorar > 10 % ni > 10 MB frente a v1.1.
- Given un archivo de 1 MB, Then resaltado listo < 50 ms (o plan S89) y wrap sin congelar.
- Given 50 ciclos de maximizar/restaurar, Then no hay fuga de RAM > 10 MB.
- Given el panel de uso, Then abre < 1 s con caché caliente y 0 wakeups cerrado.
- Given `docs/v1-2-resultados.md`, Then cada AC aparece con evidencia o «manual pendiente».
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y los pares de contraste de `agm-theme` (NFR-8) si se añaden tokens.
- Given que termina cada prueba/compilación en Windows, Then se borran la copia de `scripts/sync-win.sh`, sus `target\`, ejecutables, capturas/logs sueltos y `%TEMP%\agm-*` (CLAUDE.md); tras fusionar se borra el `target/` del worktree WSL.
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas. QA FOCALIZADO (S84): diff + tests de los crates tocados + solo los criterios de riesgo no verificados por Dev; SIN mediciones NFR ni repetir el e2e del Dev (las mide la story 66). QA valida contra el PRD §2c y architecture §10, no solo que funcione.
**Notas de arquitectura:** §6, §10 (R20–R31).

## 🔗 Relacionado
[[50-cierre-v1-1-nfr]] · `docs/prd.md` §2c · `docs/architecture.md` §10
