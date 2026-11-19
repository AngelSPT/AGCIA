# Toolchain (S2)

- Windows (compila `agm-app`/`agm-ui`): rustc/cargo stable (verificado 1.100.0, msvc), VS Build Tools 2022 + Windows SDK 10.0.26100. Se invoca por ruta completa: `/mnt/c/Users/angel/.cargo/bin/cargo.exe`, desde `/mnt/c` (nunca desde una ruta UNC).
- WSL (compila `agm-helper`, `agm-proto`): `~/.cargo/bin/cargo` (stable; verificado 1.96.0). Añadir `~/.cargo/bin` al PATH.
- `rust-toolchain.toml` fija el canal `stable` (rustup de cada lado resuelve su versión).
- Dependencias críticas fijadas con `=` en `[workspace.dependencies]`: `gpui-pre =0.3.12`, `alacritty_terminal =0.26.0`.
- Compilar en Windows desde WSL: `scripts/sync-win.sh` copia el repo a `C:\Users\angel\dev\agm` (sin `target/`, `spike/`, `docs/`); `scripts/check.sh` encadena sync + build Windows + build WSL + `cargo tree` + `cargo deny`.
- Licencias: `deny.toml` (requiere `cargo install cargo-deny --locked`).
