# 50 — Cierre de v1.1: NFR y checklist manual
**Objetivo:** medir y documentar que v1.1 cumple los NFR y los AC de FR-27…35, y dejar el checklist manual para el usuario.
**Cubre:** todos los FR-27…35, NFR-1, NFR-2, NFR-4, NFR-6, NFR-7, NFR-10; R14–R19.
**Dependencias:** 39–48 (la 49 solo si se hizo).
**Alcance — incluye:**
- Mediciones con 10 terminales: NFR-4 (Private WS), NFR-7, NFR-1, NFR-2, NFR-6 (`startup.ps1`, `--bench latency`, `idle.ps1`, `ram.ps1`) frente a los números de cierre de v1 (`docs/v1-resultados.md`); listado del árbol WSL 21 k.
- `bench/noconsole.ps1` final (cero ventanas en frío, reenganche y `wsl --shutdown`).
- `docs/v1-1-resultados.md` con cifras antes/después, capturas y estado de cada AC; checklist manual del usuario (Alt+F/readline, selector nativo, Explorador/VS Code, DPI, barra de título).
- Actualizar `PROJECT-STATE.md` y deuda residual en `docs/stories/README.md`.
**No incluye:** funcionalidad nueva; solo defectos menores de documentación o medición (el resto vuelve como story).

**Riesgos técnicos que Dev y QA deben cubrir**
1. Medir con binarios base/nuevo alternados y ventana activa; frío real tras reinicio solo si el usuario lo permite.
2. NFR-4 con 10 terminales respecto a la referencia Private WS; si supera los 150 MB, informar «Marginal» con la cifra.
3. Limpieza de residuos de Windows tras cada medición (CLAUDE.md).

**Criterios de aceptación**
- Given los benchmarks, Then NFR-1 < 300 ms, NFR-2 < 10 ms, NFR-6 < 1 %, NFR-7 < 2 s y NFR-4 < 150 MB con 10 terminales (o «Marginal» documentado), sin regresión > 10 % del árbol ni > 10 MB de RAM frente a v1 con los mismos paneles.
- Given `noconsole.ps1`, Then 0 ventanas de consola.
- Given `docs/v1-1-resultados.md`, Then cada AC de FR-27…35 aparece con su evidencia o marcado «manual pendiente».
- Given `bench/startup.ps1`, `--bench latency` (n ≥ 200) e `idle.ps1` (6 `claude`, 5 min, n = 3), Then NFR-1 < 300 ms, NFR-2 app p50 < 10 ms (holgura ≥ 1 ms) y NFR-6 < 1 %, sin empeorar más de 5 ms, 1 ms y 0,1 puntos respecto a master (cifras antes/después citadas; binarios base/nuevo alternados, ventana activa).
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y los pares de contraste de `agm-theme` (NFR-8) si se añaden tokens.
- Given que termina cada prueba/compilación en Windows, Then se borran la copia de `scripts/sync-win.sh` (`C:\Users\angel\dev\<tuya>` con su `target\`), ejecutables copiados, capturas/logs/JSON sueltos en `C:\Users\angel\dev\` y `%TEMP%\agm-*`; lo que deba conservarse se trae antes a `docs/qa`/`bench/results`; tras fusionar se borra el `target/` del worktree WSL (CLAUDE.md, regla del usuario 2026-11-23). Una sola copia de compilación de Windows viva por subagente.
**Cómo verificar:** `scripts/check.sh`, scripts de `bench/`, capturas en `docs/qa/50/`. QA valida contra el PRD §2b y §9, no solo que funcione.
**Notas de arquitectura:** §6 (NFR), §9.

## 🔗 Relacionado
[[37-cierre-v1-nfr]] · [[49-spike-arrastre-hacia-explorador]] · `docs/prd.md` §2b
