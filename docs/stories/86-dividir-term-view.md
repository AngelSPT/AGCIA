# 86 — Dividir `term_view.rs` y mover el bench tras `test-hooks`
**Objetivo:** Convertir `crates/agm-ui/src/term_view.rs` (3206 líneas) en `term_view/` (paint, input, rows, bench) y dejar el código de bench y los locks de instrumentación fuera del binario de producción.
**Cubre:** FR-79 (a, b) · S250.
**Referencias:** architecture §14.2 (FR-79); S250; R57, R67.
**Dependencias:** 84
**Paralelizable con:** 85 (ola 2; archivos disjuntos).
**Archivos a tocar (86):** `crates/agm-ui/src/term_view.rs` → `term_view/mod.rs` + `term_view/{paint,rows,input,bench}.rs`; `crates/agm-ui/Cargo.toml` solo si hace falta.
**No tocar:** `tabs*` (85), `agm-core`.
**Alcance — incluye:**
- Mover sin cambiar firmas: `mod.rs` (structs `TermView`, `TermConfig`, `Probe`, `Tput`), `paint.rs` (`paint`), `rows.rs` (`Run`, `RowData`, `RowCache`, `build_row`), `input.rs` (`on_key`, ratón, IME, pegado), `bench.rs`.
- Todo el bench (`start_bench`, `BenchSpec`, `Tput`, `Probe` y sus usos) bajo `cfg(feature="test-hooks")`; `paint` solo toma los locks de `tput`/`probe` bajo esa cfg (S250: no se crea feature `bench`).
- Comprobar que el harness de QA (que ya compila con `--features test-hooks`) sigue funcionando.
**No incluye:** optimizar `paint` (89) o cambiar comportamiento.

**Riesgos técnicos que Dev y QA deben cubrir**
1. `Probe`/`Tput` se usan también para NFR-2/3: deben seguir disponibles con `test-hooks` y producir los mismos números (R67).
2. Los tests unitarios de `term_view` que acceden a privados: ajustarlos a `pub(super)` sin ampliar la API pública.
3. El binario release no debe contener símbolos de bench (`strings`/`nm`).

**Criterios de aceptación**
- Given el diff, Then solo movimiento (más las `cfg`), sin cambios de lógica (FR-79 AC2).
- Given `cargo build --release -p agm-app` sin features, Then `strings agcia.exe | grep -i start_bench` no devuelve nada (FR-79 AC3).
- Given la compilación sin `test-hooks`, Then `paint` no referencia `tput` ni `probe` (FR-79 AC4; test de compilación).
- Given `--features test-hooks`, Then el arnés de bench arranca y devuelve su JSON como antes (humo).
- Given `scripts/check.sh`, Then sale 0 (fmt, clippy `-D warnings`, tests de todos los crates incl. `agm-ui`/`agm-app`, `cargo deny`, `no_literals`, contraste, build release; desde la 84). NUNCA `cargo fmt` fuera de la 84.
- Given que termina la prueba en Windows, Then se borran la copia de `scripts/sync-win.sh`, su `target\`, ejecutables y temporales (CLAUDE.md); tras fusionar se borra el `target/` del worktree.
**Pruebas:** listas de tests antes/después; compilación con y sin `test-hooks`; humo del arnés en Windows real. QA FOCALIZADO ≤ 40 min (S84): diff + documentos + solo los criterios de riesgo no verificados por Dev; SIN mediciones de rendimiento (solo la 97). QA valida contra PRD §2g y architecture §14.
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas.
**Notas de arquitectura:** §14.2 FR-79, S250, R57, R67.

## 🔗 Relacionado
[[84-check-fmt-lints]] · [[85-dividir-tabs]] · [[89-terminal-pintado-cache]] · `docs/prd.md` §2g · `docs/architecture.md` §14
