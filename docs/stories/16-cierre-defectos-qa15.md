# 16 — Defectos menores de QA 15 y backlog v1
**Objetivo:** que el harness de cierre del MVP respalde lo que dice `docs/mvp-resultados.md` y dejar el backlog v1 consolidado.
**Cubre:** defectos menores 1–4 de `docs/qa/15.md`; preparación del checklist manual del usuario.
**Dependencias:** 15.
**Alcance — incluye:**
- `bench/mvp.ps1`: el recuento de `claude` tras recuperar se ejecuta dentro de WSL (`bash -s` por stdin, sin `$(...)` mutilado) y el script sale con Fail si es < 10.
- `bench/mvp-state.json`: escenario PRD §5 = 2 proyectos WSL + 1 Windows.
- `docs/mvp-resultados.md`: cifras regeneradas y citadas tal cual de `bench/results`.
- Tests del helper: saltados de forma visible (`#[ignore]` + `--include-ignored` en `scripts/check.sh`, o `AGM_REQUIRE_HELPER=1` en `check.sh`).
- `bench/compat.ps1` (y `ime-test.ps1` si aplica): `LOCALAPPDATA`/`AGM_STATE_DIR` de prueba, sin tocar el log/estado real del usuario; usa el build `--features test-hooks`.
- Backlog v1 consolidado en `docs/stories/README.md` (observaciones abiertas de QA 09, 10, 13, 14, 15; Nerd Font; OSC 52 sin tope; CPU del árbol Windows).
**No incluye:** pruebas con teclado real ni `wsl --shutdown` real (verificación manual del usuario).
**Criterios de aceptación**
- Given `bench/mvp.ps1`, When se ejecuta, Then informa 10/10 `claude` tras recuperar y falla si son menos (probado forzando un panel sin claude).
- Given `docs/mvp-resultados.md`, Then cada cifra coincide con un JSON de `bench/results`.
- Given `cargo test` normal, Then los tests del helper aparecen como ignorados/saltados, no como `ok`.
- Given `compat.ps1`, Then `%LOCALAPPDATA%\agm` real no cambia (hash del log antes/después).
**Notas de arquitectura:** architecture §5–§6.
