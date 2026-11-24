# 61 — Arrastrar archivos del árbol o Explorador a la terminal
**Objetivo:** Soltar archivos sobre un panel de terminal inserta sus rutas seguras sin ejecutar nada.
**Cubre:** FR-47.
**Dependencias:** 59, 60.
**Paralelizable con:** 62 (cadena X).
**Archivos a tocar:** `crates/agm-ui/src/{term_view,tabs,tree_view}.rs`, `crates/agm-core/src/pathfmt.rs`
**Alcance — incluye:**
- `TermView`: `on_drop::<DragRow>` y `on_drop::<ExternalPaths>` + `drag_over` con resalte por token.
- Rutas relativas a la raíz del proyecto si están dentro, absolutas WSL si no; Shift ⇒ absolutas; `C:\…` ⇒ `/mnt/c/…` en WSL; separadas por espacio, sin Intro, bracketed paste si activo (`pathfmt` de la 59).
- Sin sesión viva ⇒ aviso y nada se escribe; mover dentro del árbol y arrastre hacia el Explorador no cambian.
**No incluye:** ruta de PNG (ya en 60).

**Riesgos técnicos que Dev y QA deben cubrir**
1. Nombres con saltos de línea, `$`, `;`, comillas.
2. Coexistencia con el DnD interno de la 47 y con `start_external_drag` de la 49.

**Criterios de aceptación**
- Given 3 archivos del árbol en un shell WSL, Then se insertan 3 rutas válidas (`test -e`) en una línea sin ejecutarla.
- Given ruta dentro del proyecto, Then relativa; fuera o con Shift, absoluta.
- Given nombres hostiles, Then el test `printf %s` sobre la línea no inyecta.
- Given `claude` en ejecución, Then la ruta aparece como texto pegado y no se envía.
- Given `C:\Users\…\a b.txt` desde el Explorador, Then sale `/mnt/c/Users/…/'a b.txt'`.
- Given sin sesión viva, Then no hace nada y avisa; mover dentro del árbol no regresiona.
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y los pares de contraste de `agm-theme` (NFR-8) si se añaden tokens.
- Given que termina cada prueba/compilación en Windows, Then se borran la copia de `scripts/sync-win.sh`, sus `target\`, ejecutables, capturas/logs sueltos y `%TEMP%\agm-*` (CLAUDE.md); tras fusionar se borra el `target/` del worktree WSL.
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas. QA FOCALIZADO (S84): diff + tests de los crates tocados + solo los criterios de riesgo no verificados por Dev; SIN mediciones NFR ni repetir el e2e del Dev (las mide la story 66). QA valida contra el PRD §2c y architecture §10, no solo que funcione.
**Notas de arquitectura:** §10.5b (S105).

## 🔗 Relacionado
[[48-portapapeles-windows-y-drop-externo]] · `docs/prd.md` §2c · `docs/architecture.md` §10
