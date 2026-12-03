# 150 — Protocolo y helper de captura de scrollback
**Objetivo:** Añadir `CAPTURE_REQ 0x18` / `CAPTURE_DATA 0x98` (feature `capture`): el helper captura el scrollback de un panel con `tmux capture-pane`, busca en él y devuelve solo posiciones de coincidencia.
**Cubre:** FR-109 (S325, S334) · architecture §18.
**Referencias:** docs/architecture.md §18.1–18.2; `crates/agm-helper/src/tmux.rs` (`exec`, argv, validación `valid_tmux_name`, `MAX_INFLIGHT`, OUT_CAP 64 KiB: no sirve aquí); `agm-proto` (`TmuxOp`, `tmux_scroll_args`).
**Dependencias:** 149. **Paralelizable con:** 155.
**Archivos a tocar:** `crates/agm-proto/src/lib.rs`, `crates/agm-helper/src/{main.rs,capture.rs}`.
**No tocar:** `TMUX_REQ`/`TmuxOp` existentes; `agm-core`/`agm-ui`; `PROTO_VERSION`.

**Supuestos**
- S334: `capture-pane -p -S -50000 -t =<sesión>:` (sin `-J`: una fila = una línea) con tope de salida 16 MiB y timeout 2 s; búsqueda literal (sensible a mayúsculas opcional) hecha en el helper; respuesta `{lines, history, matches:[{line,col,len}], truncated}` (tope 5 000), **sin texto de las líneas**.
- Petición cancelable al llegar otra de la misma sesión; como mucho 2 capturas a la vez.
- Privacidad: solo lectura, nada sale de la máquina, sin contenido de sesiones/transcripts en logs ni en caché de disco (architecture §18, R100).

**Criterios de aceptación**
- Given socket o sesión no válidos, Then `ERROR invalid` y no se ejecuta `tmux`.
- Given un scrollback de 50 000 líneas con una coincidencia en la línea 10, Then `matches` la devuelve con `line`/`col`/`len` correctos y la respuesta no contiene el texto de las líneas.
- Given más de 5 000 coincidencias, Then `truncated = true`.
- Given un `HelloOk` antiguo, Then sin feature `capture`; `PROTO_VERSION == 1`.
- Given tmux ausente o sin sesión, Then código de error (`notmux`/`failed`) sin pánico.
- `scripts/check.sh` verde; tests puros sin gpui donde aplique. QA focalizado (funcional + tests): **sin mediciones de rendimiento** (solo la 170, S340).

## 🔗 Relacionado
[[architecture]] §18 · `docs/prd.md` §2j
