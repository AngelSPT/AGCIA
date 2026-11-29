# 84 — Salud del build: formato único, lints y check.sh completo
**Objetivo:** Poner la red de seguridad antes de los refactors: un `cargo fmt` único (commit solo-formato), `[workspace.lints]` heredado, clippy sin avisos y `scripts/check.sh` que ejecuta fmt, clippy, tests de TODOS los crates (incl. `agm-ui` y `agm-app` en Windows) y build release.
**Cubre:** FR-78 · S211, S248.
**Referencias:** architecture §14.2 (FR-78); S248; R58.
**Dependencias:** —
**Paralelizable con:** ninguna (primera y sola: el `cargo fmt` toca casi todos los archivos; ninguna otra story ni worktree activo).
**Archivos a tocar (84):** `Cargo.toml` (`[workspace.lints]`), `crates/*/Cargo.toml` (`[lints] workspace = true`), `scripts/check.sh`, `.git-blame-ignore-revs`, `crates/agm-core/examples/remote.rs` (clippy), y todo `*.rs` solo por formato.
**No tocar:** lógica de cualquier crate (el único cambio en `.rs` aparte de formato son los arreglos de clippy, en commit aparte).
**Alcance — incluye:**
- Commit 1, solo formato: `cargo fmt --all` (excepción acotada y única a la regla «nunca cargo fmt» de las stories, S248); su hash va a `.git-blame-ignore-revs`. Antes y después, `cargo test --workspace` en WSL idéntico.
- `[workspace.lints]` mínimo: `rust: unused_must_use="deny"`; `clippy: dbg_macro="warn", todo="warn"` (sin `pedantic`); cada crate lo hereda.
- Commit 2: corregir lo que haga fallar `cargo clippy --workspace --all-targets -- -D warnings` (incluido el ejemplo `remote` de agm-core, E4 v1.5), sin cambiar comportamiento.
- `scripts/check.sh`: añade `cargo fmt --all --check`, clippy `-D warnings`, `cargo.exe test -p agm-ui -p agm-app` en la copia de Windows (los tests que ya existen: 24 archivos con `#[test]`), `cargo build --release` y al final imprime y documenta en cabecera el tiempo total.
**No incluye:** refactors (85/86), cambios de comportamiento, `cargo deny` (ya está).

**Riesgos técnicos que Dev y QA deben cubrir**
1. Tests de `agm-ui`/`agm-app` que nunca se han ejecutado en CI pueden fallar o depender de GPUI/ventana: aislarlos con `#[ignore]` documentado solo si es imposible en Windows sin escritorio; cada exclusión se anota en el script.
2. El commit de formato no debe mezclarse con lógica (revisión por `git diff -w --stat`).
3. Tiempo total de `check.sh`: si pasa de ~15 min, ofrecer `--quick` (sin release) sin quitar nada del modo completo.

**Criterios de aceptación**
- Given master tras la story, When `scripts/check.sh`, Then sale 0 y documenta su duración (FR-78 AC1, AC2).
- Given un fallo de formato, de clippy o de un test de `agm-ui` introducido a propósito, Then `check.sh` sale ≠ 0 en cada caso (FR-78 AC1).
- Given un crate cualquiera, Then hereda `[workspace.lints]` (FR-78 AC3; `cargo metadata`/grep de `[lints]`).
- Given el commit 1, Then `git diff -w` no muestra cambios de lógica y `.git-blame-ignore-revs` lo lista.
- Given `scripts/check.sh`, Then sale 0 (fmt, clippy `-D warnings`, tests de todos los crates incl. `agm-ui`/`agm-app`, `cargo deny`, `no_literals`, contraste, build release; desde la 84). NUNCA `cargo fmt` fuera de la 84.
- Given que termina la prueba en Windows, Then se borran la copia de `scripts/sync-win.sh`, su `target\`, ejecutables y temporales (CLAUDE.md); tras fusionar se borra el `target/` del worktree.
**Pruebas:** unitarias existentes; verificación negativa de cada paso de `check.sh` con un fallo inducido (se revierte). QA FOCALIZADO ≤ 40 min (S84): diff + documentos + solo los criterios de riesgo no verificados por Dev; SIN mediciones de rendimiento (solo la 97). QA valida contra PRD §2g y architecture §14.
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas.
**Notas de arquitectura:** §14.2 FR-78, S248, R58.

## 🔗 Relacionado
[[83-cierre-v1-5-nfr]] · [[85-dividir-tabs]] · [[86-dividir-term-view]] · `docs/prd.md` §2g · `docs/architecture.md` §14
