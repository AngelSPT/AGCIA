# 122 — Bug: caída o cuelgue al abrir el 6.º panel de terminal
**Objetivo:** Encontrar y corregir la causa de que AGCIA se caiga (código de salida `0xc000041d`, excepción no controlada en un callback de usuario de Win32) o se cuelgue al arrancar el sexto terminal de una pestaña, sin necesidad de tocar el zoom.
**Origen:** QA 105 (docs/qa/105.md, punto 4): 2 caídas y 1 cuelgue en 3 intentos con 6 paneles, también con pausas largas entre divisiones, en master + 105. No comprobado contra versiones anteriores.
**Referencias:** NFR-7 (restauración de 10 paneles: la story 97 midió 10 paneles con START_POOL=10 sin caídas → probable regresión posterior a 97 o dependiente del modo de apertura), `crates/agm-ui/src/tabs/start_queue.rs`, `term_view`, `agm-core::diag` (panic hook, `catch_task`), vendor `gpui-pre-windows` (dispatcher, WndProc).
**Prioridad:** alta (bloquea la medición 117 y el uso real con muchos paneles).

**Alcance**
- Reproducir con test-hooks (dividir hasta 6–10 paneles con `--cmd bash`), capturar la causa: `agm.log` (panic hook), volcado/WER (`%LOCALAPPDATA%\CrashDumps` si está habilitado para el proceso de prueba), o ejecución bajo depurador (cdb/WinDbg si están disponibles).
- Bisecar: v1.6 cerrada (`b92b40d`/merge 97), tras 118–121, tras 99 (tema activo), tras 102/104/105. Identificar el commit que lo introduce.
- Corregir la causa raíz (no enmascarar con `catch_unwind` en el WndProc salvo como red adicional) y añadir una prueba que abra 10 paneles y compruebe que la app sigue viva.

**Criterios de aceptación**
- Given 10 divisiones sucesivas con `--cmd bash`, Then la app no cae ni se cuelga (5 repeticiones seguidas) y la UI responde.
- Given la restauración de 10 paneles (escenario NFR-7 de la 97), Then sin caída.
- Informe con causa raíz y commit que la introdujo. `scripts/check.sh` verde.
