# 01 — Workspace Cargo, crates vacíos, deny y bench
**Objetivo:** dejar el workspace compilando en Windows y WSL con la política de licencias y el harness `bench/` promovido.
**Cubre:** restricciones PRD §6 (núcleo sin UI), R6 (licencias); criterio de licencia de arquitectura §5.
**Dependencias:** ninguna.
**Alcance — incluye:** `Cargo.toml` raíz y `crates/{agm-core,agm-ui,agm-proto,agm-helper,agm-app}` (solo `lib.rs`/`main.rs` mínimos); versiones fijadas con `=` (`gpui-pre =0.3.12`, `alacritty_terminal =0.26.0`); `rust-toolchain`/doc de toolchain (S2); `deny.toml` que prohíbe GPL/AGPL/LGPL; copia de `spike/bench/` a `bench/` sin cambiar el método; script `scripts/sync-win.sh` (derivado de `spike/sync-win.sh`) y `scripts/check.sh`. **No incluye:** lógica, ventana, helper real.
**Criterios de aceptación**
- Given el repo limpio, When `cargo build --workspace` en Windows (`cargo.exe`) y `cargo build -p agm-helper -p agm-proto` en WSL, Then ambos terminan sin errores.
- Given `agm-core`, When `cargo tree -p agm-core`, Then no aparece `gpui*` (solo `agm-ui` lo importa).
- Given el árbol de `agm-app`, When `cargo deny check licenses`, Then sale 0 y no hay GPL.
**Cómo verificar:** `scripts/check.sh` (= `cargo build --workspace && cargo tree -p agm-core | grep -c gpui` debe dar 0 `&& cargo deny check licenses`); `diff -r spike/bench bench` solo difiere en rutas.
**Notas de arquitectura:** crates y reglas en architecture §1; harness §6. `agm-proto` sin I/O.
