# Compatibilidad del terminal con el TUI de Claude (PRD §4) — story 06

Verificado con AGCIA (`agcia.exe`, release) en Windows 11, WSL2 Ubuntu, `bash` y `claude` 2.1.328, **con y sin tmux** (`bench/compat.ps1`, `bench/compat.ps1 -Tmux`; socket tmux propio).
Los escenarios automáticos inyectan teclado/ratón reales con `SendInput` y leen la rejilla por el modo remoto (`--remote-file`); los visuales dejan PNG y se revisaron a ojo (`bench/visual.ps1`, `claude` real, con y sin tmux).

| Ítem PRD §4 | Estado | Cómo / notas |
|---|---|---|
| Color verdadero 24 bit | ✓ | `compat.ps1 color` + PNG; `claude` pinta su logo/colores RGB. |
| Pantalla alternativa (sin restos) | ✓ | `less` entra/sale; vuelve el contenido previo. Con tmux, tmux mantiene ALT_SCREEN y se comprueba por contenido. |
| Ratón SGR (clic, rueda, arrastre) | ✓ | `^[[<0;x;yM/m`, rueda `<64/<65`, arrastre `<32`, también con tmux. **Shift+ratón** fuerza la selección local (convención xterm). |
| Pegado entre corchetes (DEC 2004) | ✓ | Ctrl+Shift+V (y Shift+Insert): `ESC[200~…ESC[201~` una vez; `\n` → `\r`. |
| Eventos de foco (DEC 1004) | ✓ | `ESC[O`/`ESC[I` al perder/ganar foco, con y sin tmux. |
| Shift+Enter = `ESC CR`; Backspace = DEL | ✓ | `compat.ps1 keys` e `ime-test.ps1` (040A/080A). |
| Sincronización DEC 2026 | ✓ | alacritty retiene el frame hasta `ESC[?2026l` o su timeout; **la app repinta al vencer el timeout aunque no llegue más salida** (temporizador tras cada `Wakeup`, `after_output`). Test unitario `dec2026_retiene_y_vence_sin_mas_salida` y escenario `sync`. |
| Teclado extendido / Kitty | ⚠ degradación documentada | ConPTY no reenvía `CSI > u` / `CSI ? u` (sondeado con `AGM_KITTY=1`: ni el modo ni la respuesta llegan), así que el protocolo Kitty es inalcanzable por la ruta (a). Se usan secuencias xterm clásicas: Shift+Enter = `ESC CR` (lo que `claude` acepta), Alt+tecla = `ESC tecla`, Ctrl+letra, F1–F12, modificadores `CSI 1;m`. tmux conserva `extended-keys on` pero la app no genera CSI-u. |
| Redimensionado sin duplicar pantalla ni corromper scrollback | ✓ | 900×600 → 1500×900 → 1000×700 con bash y con `claude` (PNG): una sola copia del contenido; `less` mantiene la barra en la última fila tras redimensionar. |
| UTF-8 sin cortes; emoji y ancho doble | ✓ | Test de cortes en cada byte (core); `日本語 😀 ñ AB|` alineado (PNG `wide` y `claude`). VK_PACKET: ver abajo. Limitación: los glifos Nerd Font/Powerline del prompt del usuario (zona privada) salen como cajas con *Cascadia Mono* (falta fuente de respaldo); no afecta a `claude`. |
| Scroll del historial y selección/copiar sin romper el modo ratón | ✓ | Sin tmux: rueda y Shift+RePág/AvPág/Inicio/Fin recorren 10 000 líneas locales; selección con arrastre, doble clic (palabra), triple (línea), copia al soltar y Ctrl+Shift+C / Ctrl+Insert. Con tmux (ratón activo) la rueda entra en el copy-mode de tmux y su selección llega al portapapeles por OSC 52; **Shift+arrastre** = selección local. |
| Cierre de panel/ventana sin cuelgues | ✓ | Cierre en ~50 ms con bash/tmux y con `claude` (QA 05: 46 ms); la sesión tmux sobrevive. |
| Igual con y sin tmux (`allow-passthrough on`) | ✓ | Mismos escenarios con ambos modos; ver notas de DA1/DA2. |

## Respuestas del terminal (DA1/DSR/OSC)
`agm-core::term` responde: DA1 `ESC[?6c`, DA2, DSR 5/6 (CPR), consultas de color OSC 4/10/11/12 (paleta de la consola de Windows), tamaño CSI 14 t/18 t, y OSC 52 de **escritura** (portapapeles). OSC 52 de **lectura** se ignora a propósito (exfiltración). Dentro de tmux, DA1/DA2 los contesta tmux (su propio emulador); sin tmux, la app.

## Hallazgos de QA 05 resueltos
- **Mojibake con VK_PACKET: no era un defecto de la app.** Windows PowerShell 5.1 lee un `.ps1` sin BOM como cp1252, así que un literal `日` del script se convertía en U+00E6 U+2014 U+00A5 antes de inyectarse, y la app lo codificaba fielmente (`c3 a6 e2 80 94 c2 a5`; `ñ` → `c3 83 c2 b1`). Comprobado: el mismo script con BOM da `0x65E5`; con `bench/unicode-test.ps1` (puntos de código, sin literales) `ñ é € 日本語 😀` (par sustituto) llegan exactos por `KEYEVENTF_UNICODE`, y el caso de control reproduce los bytes erróneos. IME/dictado reales no se ven afectados por esto; IME CJK real sigue sin probarse a mano (A7).
- **`less` desplazado: no reproducible.** `less` de 300 líneas empieza en la fila 0 y su barra queda en la última fila, tras arrancar y tras redimensionar (con y sin tmux). La captura de QA probablemente se tomó durante un redimensionado/antes del reflujo; sin evidencia de defecto.
- **Overflow en atenuado (SGR 2)** (`fg*2/3` en u8): corregido con `dim()` en u16 + test.

## Rendimiento (NFR-5)
Ver `bench/results/agm-none-throughput-*.json` (n = 5, `--bench throughput`, 100 MB y `seq 1 5000000`).

| Caso (n = 5) | fps p50 | p99 de frame p50 (p95) | Tiempo p50 | MB/s |
|---|---|---|---|---|
| `cat` 100 MB sin tmux | 172 | 10,7 ms (11,2) | 2,20 s | 46 |
| `seq 1 5000000` sin tmux | 179 | 8,9 ms (9,3) | 1,74 s | 25 |
| `cat` 100 MB con tmux | 175 | 10,3 ms (10,8) | 6,55 s | 14 |
| `seq 1 5000000` con tmux | 177 | 9,4 ms (10,2) | 2,95 s | 2,0 |

NFR-5 **Pasa** en los cuatro (≥ 60 fps y p99 < 16,7 ms). El tiempo con tmux lo fija tmux (como en el spike). Una primera pasada idéntica dio cifras equivalentes (fps 167–179, p99 ≤ 10,8 ms) mientras el otro Dev compilaba. Método: fps = paints del terminal / tiempo total; p99 = intervalo entre paints dentro de cada repetición; fin = primer paint tras ver `__DONE__` en la rejilla.
