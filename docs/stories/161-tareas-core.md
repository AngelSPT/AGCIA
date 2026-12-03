# 161 — Tareas por proyecto: modelo, lectura y sugerencias
**Objetivo:** Módulo puro `agm_core::tasks`: parseo y validación de `.agcia/tasks.toml`, bytes a escribir en el shell, confianza por sha256 y sugerencias autodetectadas (sin ejecutar).
**Cubre:** FR-110 (S335) · architecture §18.
**Referencias:** docs/architecture.md §18.2; `agm-core/src/{settings.rs (toml, project_key),termpaste.rs (text_bytes),tree.rs (Root),shortcuts.rs (check_dynamic, story 148)}`; `helper_client` (lectura de archivo en WSL).
**Dependencias:** 148. **Paralelizable con:** 158.
**Archivos a tocar:** `crates/agm-core/src/{tasks.rs,lib.rs}` (+ estado de confianza en la biblioteca de estado ya existente o `tasks-trust.json`).
**No tocar:** UI; `shortcuts.rs` (solo se usa `check_dynamic`).

**Supuestos**
- S335: `[[task]] name, command, dir?, key?`; `command` de una línea (sin `\n`/controles), ≤ 500 car.; nombres únicos 1–60 car.; `dir` relativo a la raíz, sin `..`; `key` validada con `check_dynamic`.
- `run_bytes(task, bracketed)` = `text_bytes(command)` + `\r`; el nombre nunca entra en el comando (AC2).
- Confianza: `trust(sha256(tasks.toml), task)` guardada en la carpeta de estado; la primera ejecución o un cambio del archivo exige confirmación mostrando el comando exacto.
- Sugerencias: scripts de `package.json`, objetivos de `Makefile` y comandos fijos de `Cargo.toml` (`cargo build/test/run`); solo datos, jamás ejecución (AC3).

**Criterios de aceptación**
- Given un `tasks.toml` válido, Then se parsean nombre, comando, directorio y atajo; con TOML inválido ⇒ aviso y 0 tareas sin afectar al proyecto (AC4).
- Given un nombre hostil (`a; rm -rf ~`) y un comando con salto de línea, Then el nombre no interpola nada y el comando multilínea se rechaza (AC2).
- Given dos tareas con el mismo atajo o un atajo `Ctrl+Alt+1`, Then se rechazan con motivo (AC5).
- Given `package.json` con scripts, Then `suggest` los lista sin ejecutar nada (AC3).
- Given un `tasks.toml` modificado, Then la confianza previa deja de valer (sha256).
- `scripts/check.sh` verde; tests puros sin gpui donde aplique. QA focalizado (funcional + tests): **sin mediciones de rendimiento** (solo la 170, S340).

## 🔗 Relacionado
[[architecture]] §18 · `docs/prd.md` §2j
