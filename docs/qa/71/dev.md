# Story 71: evidencias del Dev (2026-11-25)

Latencia del canal de scrollback (`docs/qa/71/latencia-dev.json`). No es una medición NFR: esas corresponden a la story 75.

| Camino | Query p50 / p95 | Goto p50 / p95 | n |
|---|---|---|---|
| Windows → pool del helper (feature `tmux`) | 5,74 / 25,5 ms | 5,72 / 23,0 ms | 40 |
| Windows → `wsl.exe` (modo degradado) | 841 ms | 874 ms | 8 |
| Primera orden por el helper (incluye lanzarlo) | 853 ms | | 1 |
| WSL local → helper (`tests/tmux71.rs`) | 2,63 ms (todas las órdenes) | | 30 |

Cómo se reproduce:
- WSL: `cargo test -p agm-core --test tmux71 -- --nocapture`. Para la compatibilidad con un helper antiguo real, añade `AGM_OLD_HELPER_BIN=<agm-helper compilado de master>`.
- Windows: `cargo test -p agm-core --features test-hooks --test tmux71_win -- --nocapture` con `AGM_HELPER_BIN=/ruta/WSL/agm-helper`. Usa un helper aislado, nunca el instalado, y un socket tmux propio `agm-d71-win-*`.

Compatibilidad comprobada:
- Un helper de `master` (sin `tmux`) no recibe la trama 0x12 y la ruta se degrada con un único aviso.
- Si se le envía una 0x12 en bruto, el helper de `master` la descarta y sigue respondiendo al siguiente `Hello`.
- Un helper falso sin la feature produce el mismo resultado.
- El degradado real por `wsl.exe` (WSL→wsl.exe y Windows) funciona.

## Discrepancia con el AC 2

La story dice «fondo ⇒ offset 0; extremo superior ⇒ offset máximo». La arquitectura (§11.3) define en cambio `offset = history − pos`, contado desde arriba como el desplazamiento de una barra. Con esa fórmula:
- en el fondo, `offset` = máximo (`content − viewport`);
- en el extremo superior, `offset` = 0.

Se ha implementado la fórmula de la arquitectura. Para la distancia al fondo existen `pos` y `at_bottom()`.

## 🔗 Relacionado
[[71-tmux-scroll-helper-y-core]] · `docs/architecture.md` §11.3
