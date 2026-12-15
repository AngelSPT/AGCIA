# Resultados de cierre conjunto v1.7 → v1.9 (Story 170, FR-113)

- **Fecha:** 2026-12-14
- **Rama / base medida:** `master` v1.9 (`8f8c17d` + fixes menores de `input_gate.rs` y `gitagents.rs`) frente a la línea base `v1.7` (`554ce50`), alternando rondas en la misma máquina.
- **Incluye:** v1.8 completo (126–147), v1.9 completo (148–169), soporte general Antigravity (`5e742d1`), hotfix selección local + `Ctrl+C` (`395e032`), maximizar editor (`60a0607`) y selección con clic izquierdo + scroll en editor y terminal (`c096494`).

## 1. Suite general y puertas de calidad

- `cargo fmt --all --check`: **OK**
- `scripts/embed-helper.sh` (`x86_64-unknown-linux-musl`, estático): **OK** (`agm-helper 0.1.0 (proto 1)`)
- `clippy -D warnings` (WSL y Windows `--workspace --all-targets`): **OK** (0 warnings)
- `agm-theme` (contraste NFR-8, `no_literals` NFR-9, `no_dark`, `titlebar`, 0 dependencias): **OK** (34/34)
- `agm-core` sin `gpui`, `no_console_window`, `cargo deny check`: **OK**
- Tests WSL (`agm-proto`, `agm-helper`, `agm-tree`, `agm-fsops`, `agm-git`, `agm-md`, `agm-core --include-ignored`, `panel_driver --include-ignored`) y Windows (`agm-ui`, `agm-app`): **OK**
  - Correcciones mínimas de cierre aplicadas: eliminada entrada duplicada de `tabs/tasks_glue.rs` en `crates/agm-ui/src/input_gate.rs::RESET_OWNERS` y aislado `HOME` en `crates/agm-helper/tests/gitagents.rs::timeout_mata_el_grupo_entero_sin_huerfanos_en_git_y_en_claude`.
- Helper reinstalado en `~/.local/bin/agm-helper` (respaldo previo en `~/.local/bin/agm-helper.agm-bak`), `proto 1`, features activas (`fsops`, `usage`, `tmux`, `stat`, `tree_depth`, `tree_ignored`, `search`, `git_show`, `transcripts`, `capture`, `antigravity`).

## 2. Comparativa NFR (`v1.7` vs `v1.9`, rondas alternadas)

| Métrica | Objetivo | `v1.7` (`554ce50`) | `v1.9` (`master`) | Veredicto |
|---|---|---|---|---|
| **NFR-1** Arranque templado (3 rondas × 10) | `< 300 ms` | `170.9 / 173.0 / 172.3 ms` (p50) | `171.0 / 172.6 / 172.3 ms` (p50) | **PASA** (`Δ ≈ 0 ms`) |
| **NFR-2** Latencia tecla app (`--bench latency`, primer plano `FG-propio`, n=200) | `< 10 ms` | `0.85 – 0.96 ms` (p50) | `0.97 – 1.24 ms` (p50) | **PASA** (~`1 ms`) |
| **NFR-5** Throughput `cat` 100 MB (tmux, r1, n=3, 0 fallos) | sin regresión | `5,548 ms` · `13.2 MB/s` · `30.1 fps` · p99 `39.43 ms` | `5,472 ms` · `13.3 MB/s` · `30.2 fps` · p99 `38.11 ms` | **PASA** |
| **NFR-5** Throughput `seq` (tmux, r1, n=3, 0 fallos) | sin regresión | `2,819 ms` · `1.9 MB/s` · `30.2 fps` · p99 `39.33 ms` | `2,969 ms` · `1.7 MB/s` · `30.3 fps` · p99 `37.71 ms` | **PASA** |
| **NFR-6** CPU en reposo (5 min, 6 sesiones, 3 rondas) | `< 1 %` núcleo | `0.00 %` p50 (p95 `0.15–0.24 %`) | `0.00 %` p50 (p95 `0.09–0.15 %`) | **PASA** (`0.00 %` p50) |
| **NFR-7** Restaurar 10 paneles (3 proyectos, 3 rondas) | `< 2,000 ms` | `1,351 / 1,325 / 1,346 ms` (p50) | `1,316 / 1,313 / 1,347 ms` (p50) | **PASA** (`~1.32 s`) |
| **NFR-10** RAM 10 paneles (Private Working Set, 3 rondas) | `< +10 MB` vs v1.7 | `195.2 / 195.1 / 194.8 MB` | `194.8 / 195.1 / 194.7 MB` | **PASA** (`Δ −0.15 MB`) |

> Nota sobre NFR-5: el usuario dio por suficientes los resultados tras completarse la ronda 1 completa (`v1.7` vs `v1.9`, 0 fallos) y el bloque íntegro de NFR-1/2/6/7/10 (3 rondas cada uno) para proceder a limpieza e instalación inmediata de v1.9.

## 3. Manual, checklist y limpieza

- Manual de usuario y registro de atajos sincronizados en story 169 (`docs/manual-usuario.md`, `docs/checklist-manual.md` §J, 135 filas verificadas por `agm-core::shortcuts` y `agm-ui::manual_view`).
- Temporales de Windows (`C:\Users\angel\dev\agm-dev170`, `%TEMP%\agm-d170-bench`, `/tmp/agm100m.txt`) eliminados tras compilar e instalar `agcia.exe` en `C:\Users\angel\AppData\Local\Programs\AGCIA\`.
