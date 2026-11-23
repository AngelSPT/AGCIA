# Story 38 — evidencias del Dev (barra de título propia, FR-26, S54)

Entorno: Windows 11, 1 monitor 1920×1080 al 100 % (área de trabajo 1920×1032), exe `--features test-hooks`, estado `dev38-in`, socket tmux `dev38t`, helper aislado. El escritorio estaba ocupado (`GetLastInputInfo` ≈ 0 ms): **no se inyectó entrada física**. Todo lo de abajo se hizo con mensajes enviados a la ventana propia (`bench/dev38.ps1`) y `PrintWindow`.

## Verificado (sin entrada física)
| Riesgo | Resultado |
|---|---|
| 1 Sin decoraciones | Ventana sin barra nativa; cliente 1200×800 dentro de la ventana 1216×808 (8 px invisibles laterales/inferior de DWM); `DWMWA_WINDOW_CORNER_PREFERENCE` = redondeadas (leído de vuelta). El borde de 1 px (`DWMWA_BORDER_COLOR`) no admite lectura: **visualmente sin comprobar** (la ventana estaba detrás de otras). |
| 2 Arrastre/doble clic | `WM_NCHITTEST` (`hit-test-100.txt`): zona libre = `HTCAPTION` (2), «<A>» = cliente (1), botones = `HTMINBUTTON` 8 / `HTMAXBUTTON` 9 / `HTCLOSE` 20. El arrastre real y el doble clic los resuelve `DefWindowProc` sobre `HTCAPTION`: **pendiente de prueba física**. |
| 3 Snap Layouts | `HTMAXBUTTON` devuelto sobre el botón (condición del menú de Snap). Menú, Aero Snap y Win+Flechas: **pendiente de prueba física**. |
| 4 Menú del sistema | `SC_KEYMENU` abre el menú con los estados correctos (Restaurar atenuado en ventana normal) en la esquina superior izquierda; Cerrar/Minimizar/Maximizar actúan. Alt+Espacio con el foco en el terminal ya no se envía a tmux (`tabs.rs::on_key`); la tecla física queda **pendiente** (un `WM_SYSKEYDOWN` publicado no sirve: GPUI lee los modificadores del estado real del teclado). |
| 5 Bordes | Tras el parche de la story 38: izquierda 10, derecha 11, abajo 15, arriba 12 (primeros 8 px), esquinas 13/14/16/17. Antes del guardia, el primer píxel del borde derecho junto a «cerrar» devolvía `HTCLOSE`. Cursor: lo pone Windows según el código. |
| 6 Maximizado | `maximizado-100.txt`: cliente = marco DWM = área de trabajo (0,0 1920×1032); restaurar vuelve a 352,112 1216×808. Barra de tareas oculta/lateral: **pendiente**. |
| 7 DPI/multimonitor | Solo 100 %; la barra es de 32 px lógicos (GPUI). 125/150/200 % y DPI mixto: **pendiente** (hace falta cambiar la escala/otro monitor). |
| 8 Estados | `estados-barra-100.png`: reposo, hover y pulsado de minimizar/maximizar (`bg.raised` 30/30/30, `bg.surface` 23/23/23), hover y pulsado de cerrar (tinte + borde interior), inactiva, glifo restaurar en `maximizada-100.png`. Botones no enfocables por teclado (sin anillo). |
| 9 Cierre | `SC_CLOSE` -> `WM_CLOSE` -> `on_window_should_close`: la app sale y la sesión tmux sigue viva. S42 es de cerrar PESTAÑA (ver architecture §8.7); el cierre de ventana nunca pidió esa confirmación. |
| 13 Título | «AGCIA — {proyecto}» sigue a la pestaña activa (odoo-erp → Panel = «AGCIA» → agcia → odoo-erp). |
| Reversa | `AGM_TITLEBAR=native`: barra nativa oscura con el título del sistema (`native.png` no se commitea). |

Capturas: `ventana-100.png`, `estados-barra-100.png`, `maximizada-100.png`.

## Rendimiento (base = master e991b25, new = rama; test-hooks, release, alternados)
Ventana **sin primer plano** (usuario activo): GPUI limita a ~30 fps, así que las cifras absolutas de NFR-2 no valen; solo la diferencia base/new.

| NFR | base (master) | new | Δ |
|---|---|---|---|
| NFR-2 `--bench latency` n=200 ×3, app p50 (ventana sin primer plano, ~30 fps) | 35,34 / 35,71 / 35,44 ms | 35,08 / 35,04 / 35,00 ms | −0,4 ms (sin regresión; cifra absoluta **pendiente con ventana activa**) |
| NFR-2 app p95 | 40,25 / 40,01 / 40,13 | 39,99 / 39,94 / 39,69 | −0,3 ms |
| NFR-1 templado, `window` p50 (3 rondas × 10) | 180,6 / 188,7 / 186,9 (media 185,4) | 181,8 / 180,4 / 176,5 (media 179,6) | −5,8 ms |
| NFR-1 primer fotograma interno p50 (media) | 189,3 ms | 192,3 ms | +3,0 ms (≤ 5 ms) |
| NFR-1 `warm_ready` p50 (media) | 210,4 ms | 214,7 ms | +4,3 ms (≤ 5 ms; límite 300 ms) |
| NFR-6 idle 5 min ×3 (1 terminal `bash --no-tmux`, no 6 `claude`), media % de un núcleo | 0,010 / 0,021 / 0,016 | 0,010 / 0,021 / 0,021 | +0,002 puntos (límite +0,1; < 1 %) |

Pendiente: NFR-2 absoluto (p50 < 10 ms) con la ventana en primer plano y NFR-6 con 6 `claude` reales: requieren escritorio libre (`bench/fgkeep.ps1` solo con ≥ 8 s sin entrada). Scripts: `bench/gate38.ps1`; JSON en `bench/results/*dev38*`.
