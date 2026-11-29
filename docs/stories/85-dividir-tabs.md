# 85 — Dividir `tabs.rs` en submódulos (sin cambio de comportamiento)
**Objetivo:** Convertir `crates/agm-ui/src/tabs.rs` (3935 líneas) en `tabs/` con un `impl TabsView` por responsabilidad, para que las demás stories trabajen sobre archivos < 1 200 líneas.
**Cubre:** FR-79 (a) · S211, S249.
**Referencias:** architecture §14.2 (FR-79); S249; R57.
**Dependencias:** 84
**Paralelizable con:** 86 (ola 2; archivos disjuntos: `tabs*` frente a `term_view*`).
**Archivos a tocar (85):** `crates/agm-ui/src/tabs.rs` → `tabs/mod.rs` + `tabs/{startup,usage_manual,tree_editor,links_palette,close_recover,panes_ops,script,keys,render,restart,menus}.rs`; `crates/agm-ui/src/lib.rs` solo si hace falta (el `mod tabs;` no cambia).
**No tocar:** `term_view.rs` (86); cualquier otro archivo.
**Alcance — incluye:**
- Mover, sin renombrar ni cambiar firmas ni visibilidad pública, los bloques de arranque/persistencia, uso/manual, `ensure_started`/árbol/editor, enlaces/paleta/abrir, cerrar/recuperar, divisiones/paneles, guion de test (`cfg(feature="test-hooks")`), `on_key`, render, restart/confirmación y menús. Estructuras y `new` quedan en `mod.rs`; cada submódulo es `impl TabsView {…}` (los campos privados del padre son visibles a los hijos).
- Ningún archivo de `agm-ui/src` > 1 200 líneas tras esta story y la 86 (excepciones justificadas en el mensaje de commit).
- Los comentarios de módulo y `//!` se conservan; los `use` se limpian por submódulo.
**No incluye:** cualquier cambio de lógica, nombres o formato (ya hecho en la 84); `lock().unwrap()` (87).

**Riesgos técnicos que Dev y QA deben cubrir**
1. Visibilidad: algún método `fn` privado usado entre submódulos hermanos exige `pub(super)`; es lo único que se permite cambiar.
2. Conflictos con ramas en curso: ninguna story activa toca `tabs.rs` (la 85 va sola sobre ese archivo).
3. `cfg(feature="test-hooks")` debe seguir compilando con y sin la feature.

**Criterios de aceptación**
- Given el diff, Then es solo movimiento de código (verificable con `git diff --color-moved`) sin cambios de lógica (FR-79 AC2).
- Given `cargo test -p agm-ui -p agm-app --list` antes y después, Then las listas son idénticas.
- Given `cargo build -p agm-app` con y sin `--features test-hooks`, Then ambos compilan sin avisos.
- Given `wc -l crates/agm-ui/src/tabs/*.rs`, Then ninguno supera 1 200 líneas (FR-79 AC1).
- Given `scripts/check.sh`, Then sale 0 (fmt, clippy `-D warnings`, tests de todos los crates incl. `agm-ui`/`agm-app`, `cargo deny`, `no_literals`, contraste, build release; desde la 84). NUNCA `cargo fmt` fuera de la 84.
- Given que termina la prueba en Windows, Then se borran la copia de `scripts/sync-win.sh`, su `target\`, ejecutables y temporales (CLAUDE.md); tras fusionar se borra el `target/` del worktree.
**Pruebas:** suite existente + comparación de listas de tests y de una captura del arnés de QA (`AGM_TEST_SCRIPT`) antes/después. QA FOCALIZADO ≤ 40 min (S84): diff + documentos + solo los criterios de riesgo no verificados por Dev; SIN mediciones de rendimiento (solo la 97). QA valida contra PRD §2g y architecture §14.
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas.
**Notas de arquitectura:** §14.2 FR-79, S249, R57.

## 🔗 Relacionado
[[84-check-fmt-lints]] · [[86-dividir-term-view]] · [[87-panico-mutex-toast]] · `docs/prd.md` §2g · `docs/architecture.md` §14
