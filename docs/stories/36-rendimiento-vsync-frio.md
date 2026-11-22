# 36 — Rendimiento: vsync de GPUI y medidas de arranque en frío/NFR-5
**Objetivo:** dar margen a NFR-2/3 con el parche de vsync y cerrar las mediciones pendientes.
**Cubre:** FR-19 (vsync, frío real, NFR-5), A11.
**Dependencias:** 22 (latencia de fuente medida), 23. Hito v1-09; en paralelo con la 35.
**Alcance — incluye:**
- Vendorizar/parchear `gpui-pre-windows` (licencia Apache-2.0 verificada con `cargo deny`): cadena de intercambio con `FRAME_LATENCY_WAITABLE_OBJECT` (latencia de fotograma 1) manteniendo el vsync bajo demanda. Aceptación solo por medición.
- Medición de arranque en frío real tras reiniciar Windows (con caché evictada) y templado; NFR-5: investigar las paradas `max_frame_ms` de 300-340 ms («sin artefactos»).
- Medición de NFR-7 hasta que `claude --continue` esté listo (backlog 15 #4).
- Fijar `LOCALAPPDATA` de prueba en `startup.ps1`, `idle.ps1`, `ram.ps1`, `altscreen/visual/throughput.ps1` (backlog), sin tocar el estado real.
**No incluye:** cambios visuales.
**Criterios de aceptación**
- Given el parche, When corre `--bench latency` (n ≥ 200), Then NFR-2 app p50 < 10 ms con holgura ≥ 1 ms y NFR-6 sigue < 1 % (`idle.ps1`, n = 3); si no, se revierte y se documenta.
- Given un reinicio real de Windows, Then NFR-1 en frío queda medido y citado (JSON) aunque supere el objetivo.
- Given `cat` de 100 MB, Then no hay paradas > 100 ms en 20 repeticiones o queda documentada la causa.
- Given cualquier script de `bench/`, Then el hash de `%LOCALAPPDATA%\agm` real no cambia.
**Cómo verificar:** JSON en `bench/results`; `cargo deny check licenses`; hash del estado antes/después.
**Notas de arquitectura:** §8.4 (latencia/vsync), A11, R8.

**Observaciones de QA 35 (docs/qa/35.md):** en Windows cada handle abierto sobre un directorio bloquea el rename de su padre: no añadir watches por directorio ni nuevos consumidores de `full` sin tope. Modo degradado (> 8000 dirs) no ve profundidad ≥ 2 y emite `full` cada ≤ 3 s; aviso solo en log (valorar marca discreta en UI). Con ráfaga sostenida, cada vuelta al recursivo hace un recorrido completo (O8). Rename inmediato tras `Cmd::New` puede dar Acceso denegado < 0,5 s (O9).
- **De QA 23 (docs/qa/23.md, ronda 2):** NFR-2 app p50 13,9 ms (base 13,2 hoy; +0,7 ms por la 23) y 2 de 10 rondas del binario nuevo cayeron a ~38 ms (modo lento): investigarlo junto con el parche vsync.
- **De QA 34 (docs/qa/34.md):** tecla→pintado del editor ~18 ms (p99 ~34) frente a ~12 ms del terminal: un frame extra por cadencia de GPUI; reevaluar con el parche vsync. Revisar también `focus_now` (tabs.rs), que re-enfoca a 10/60/200 ms porque GPUI desenfoca tras cerrar diálogo/paleta: buscar la causa y quitar el parche si es posible.
