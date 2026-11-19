# 12 — Helper: protocolo v1, ListTree/Watch e instalador
**Objetivo:** `agm-helper --stdio` en WSL responde `Hello`, `ListTree` y `Watch`; la app lo lanza y lo habla por `wsl.exe`.
**Cubre:** FR-5 (base), parte de FR-11 (A1).
**Dependencias:** 01.
**Alcance — incluye:** `agm-proto` (tramas `u8|u32 id|u32 len`, `Hello 0x08`/`HelloOk 0x87`; tipos desconocidos descartados); `ListTree` con `ignore` (respeta `.gitignore`); `Watch` con `notify` solo sobre los directorios que devuelve `ignore`; cliente en `agm-core`; `scripts/install-helper.sh` (A5: `cargo build` en WSL + copia a `~/.local/bin`). **No incluye:** hooks, git, status line, PTYs (v1/v2).
**Criterios de aceptación**
- Given proto distinto en `HelloOk`, When la app conecta, Then avisa e ignora el helper.
- Given repo de ~20 k ficheros, When `ListTree`, Then ≲ 50 ms (referencia 19 ms vs ~4 s por UNC) y excluye lo ignorado.
- Given un fichero creado/borrado, When `Watch`, Then llega el evento < 1 s y no se agotan `max_user_watches`.
**Cómo verificar:** `cargo test -p agm-proto -p agm-helper`; `scripts/install-helper.sh && agm-helper --version`; benchmark con repo de prueba.
**Notas de arquitectura:** architecture §2 (Helper), §4; `spike/helper/PROTOCOL.md`; A4 un helper por distro y sesión.
