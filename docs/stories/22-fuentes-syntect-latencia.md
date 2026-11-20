# 22 — Fuentes embebidas, tema `syntect` y puerta de latencia de la Nerd Font
**Objetivo:** embeber las fuentes OFL, construir el tema de resaltado desde los tokens y decidir con medición la fuente del terminal.
**Cubre:** FR-21 (tipografía), FR-23 (tema `syntect`), A10, S29, S32(a); NFR-1/2/3/10 (puerta).
**Dependencias:** 21. Hito v1-02.
**Alcance — incluye:**
- TTF estáticos en `crates/agm-app/assets/fonts/` + `OFL.txt` y avisos de licencia: Space Grotesk 400/500/700; JetBrainsMono Nerd Font Mono Regular+Bold. `include_bytes!` y registro con `cx.text_system().add_fonts(..)`: Space Grotesk 400/500 antes del primer frame; la Nerd Font tras él, en tarea de fondo y antes del primer byte de PTY; fallo = Cascadia Mono, nunca error.
- `cargo deny`/revisión: las fuentes no añaden dependencias; atribución de licencias en el repo.
- Tema `syntect` construido en `agm-core::viewer` desde `syntax.*`, `terminal.bg` y `selection` (sin `.tmTheme` en disco); acento solo para cursor/selección; categorías con neutros + pocos matices que pasan ≥ 4,5:1 (par declarado en `PAIRS`).
- Puerta de latencia (A10): medir NFR-2/3 con Cascadia vs la Nerd Font (misma ruta, n ≥ 200, `--bench latency`) y NFR-1 con `startup.ps1` (n ≥ 10). Si la app p50 empeora > 0,5 ms o NFR-1 sube > 10 ms, el terminal queda con Cascadia + fallback y se documenta; si pasa, la Nerd Font es la fuente del terminal.
- Guardar JSON en `bench/results` y anotar en `docs/compat-tui.md` el resultado de glifos Nerd/Powerline.
**No incluye:** aplicar fuentes/colores a pantallas (23–25).
**Criterios de aceptación**
- Given el binario release, When arranca, Then NFR-1 sigue «Pasa» (p50 < 300 ms; presupuesto +5 ms por las fuentes del primer frame) y el peso del binario sube ≈ 5 MB (anotado).
- Given un prompt con glifos Powerline/Nerd, When se muestra en el terminal con la fuente aprobada por la puerta, Then no salen cajas (captura).
- Given la puerta de latencia, Then el informe cita los JSON y declara la decisión (Nerd Font o Cascadia + motivo).
- Given un `.rs`, `.py` y `.xml`, When se abren en el visor, Then el resaltado usa el tema derivado de los tokens y pasa el test de contraste.
- Given un fallo forzado de registro de fuente, Then la app arranca con Cascadia Mono y registra un aviso.
**Cómo verificar:** `startup.ps1`, `--bench latency`, `ram.ps1` (mide +MB de fuentes; tope NFR-10 +10 MB), capturas del prompt con Nerd/Powerline; `cargo deny check licenses`.
**Notas de arquitectura:** §8.1 (fuentes OFL, `syntect`, puerta de latencia), R8, A10.
