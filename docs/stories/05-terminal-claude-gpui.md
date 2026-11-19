# 05 — Un terminal con claude en la ventana (EntityInputHandler)
**Objetivo:** `TermView` pinta una PTY y recibe teclado vía `EntityInputHandler`; la ventana abre una sesión tmux con `claude`.
**Cubre:** FR-7 (1 panel), FR-8, NFR-1, NFR-2, NFR-3; riesgos de entrada y de arranque (architecture §5).
**Dependencias:** 02, 03, 04.
**Alcance — incluye:** `TermView` con pintado por filas sucias; `EntityInputHandler` registrado en cada paint, `on_key_down` solo para teclas especiales/atajos (Shift+Enter ⇒ `\x1b\r`, Backspace ⇒ DEL); ConPTY creada **asíncronamente tras el primer frame**; pegado entre corchetes, foco DEC 1004, ratón SGR. **No incluye:** pestañas, divisiones, persistencia.
**Criterios de aceptación**
- Given teclado español/LatAm, When `ime-test.ps1` inyecta `´a ´e ~n ^a ¨u` y AltGr `~ @ { }`, Then llegan a la PTY sin dobles entradas ni pérdidas; y a mano en la caja de `claude` (IME CJK básico: no bloqueante, A7).
- Given build release, When `startup.ps1`, Then primer frame < 300 ms p50 (n ≥ 10) con la ConPTY creada después del frame.
- Given `claude` en el panel, When `--bench latency` (200 teclas), Then app p50 < 10 ms (marginal ≤ 16) y extremo a extremo ≤ 30 ms.
**Cómo verificar:** `spike/gpui/ime-test.ps1` (copiado a `bench/`), `bench/startup.ps1`, `--bench latency`; ejecución manual de `claude`.
**Notas de arquitectura:** architecture §2, §3 (Tecla), §5 filas 1–2; spike-decision §4.
