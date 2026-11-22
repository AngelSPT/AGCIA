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
| UTF-8 sin cortes; emoji y ancho doble | ✓ | Test de cortes en cada byte (core); `日本語 😀 ñ AB|` alineado (PNG `wide` y `claude`). VK_PACKET: ver abajo. Los glifos Nerd Font/Powerline (zona privada) salían como cajas con *Cascadia Mono*; resuelto en la story 22 con JetBrainsMono Nerd Font Mono embebida (ver «Fuentes del terminal» abajo). |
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

### Re-medición story 36 (NFR-5 hoy)
Con la ventana **activa**, `cat` 100 MB con tmux, 20 repeticiones: master 180 fps / p99 6,5 ms; con el parche vsync 365 fps / p99 3,9 ms; `max_frame_ms` ≤ 11 ms (una de 39 / 62), **sin paradas > 100 ms** (las de 300-340 ms de la story 15 no se reproducen). Con la ventana **inactiva** GPUI limita a 30 fps (33,3 ms, `inactive_frame_interval`; también el binario de la story 15 da 30 fps hoy): artefacto de medición, ver `docs/stories/36-rendimiento-vsync-frio.md` y `bench/fgkeep.ps1`.

## Fuentes del terminal (story 22, puerta A10)
Terminal con **JetBrainsMonoNL Nerd Font Mono** (variante NL = sin ligaduras, S45; Regular+Bold, embebida, OFL 1.1; `crates/agm-app/assets/fonts/NOTICE.md`, licencias completas en `THIRD-PARTY-LICENSES.txt`, `agcia --licenses`), registrada en segundo plano tras el primer frame y antes de abrir la primera PTY. Fallo de registro o familia no resoluble = Cascadia Mono + aviso en el log (`AGM_FONT_FAIL=1` lo fuerza; `AGM_TERM_FONT=cascadia|nerd` fija la fuente solo para medir).

- **Glifos:** prompt de prueba (Powerline `U+E0A0..E0B6`, Nerd `U+F015/F07B/F121/E62B/F418/E718/E7A8/F17A/F489`, `U+F0219`) sin cajas con la Nerd Font (`bench/results/dev22-glyphs-nerd.png`); con Cascadia salen cajas (`dev22-glyphs-cascadia.png`, misma ruta). La primera medición (Nerd Font con ligaduras) las tenía activas; QA 22 las rechazó (`!=`→`≠`, `->`→`→`, se rompen por color/celda) y la S45 pasó a la variante **NL** (ver «Re-pasada S45»).
- **Puerta de latencia** (`--bench latency`, n = 200 × 5 rondas alternadas = 1000 por variante, `--cmd bash --no-tmux`, mismo binario con `AGM_TERM_FONT`; `agm-none-latency-dev22-gate.json` y `…-dev22-{cascadia,nerd,base}-r1..r5.json`):

| Variante | app p50 | app p95 | total p50 |
|---|---|---|---|
| Cascadia Mono | 11,47 ms | 36,5 ms | 12,03 ms |
| JetBrainsMono Nerd Font Mono | 11,54 ms | 22,2 ms | 12,07 ms |
| Control: binario de HEAD sin cambios | 11,56 ms | 38,3 ms | 12,07 ms |

  Δ app p50 Nerd − Cascadia = **+0,07 ms** (mediana de rondas +0,02; rondas −0,69…+1,49 por ruido de host) < 0,5 ms: **pasa**. El p50 absoluto (~11,5 ms) no lo introduce la fuente (HEAD sin cambios: 11,56). Frente a las cifras de la story 15 (**9,6–9,8 ms**, MVP y QA 15) hoy salen **~11,5 ms**; QA 22 compiló el commit de la 15 (`0dfa850`) y lo midió alternado con la base: 10,4–11,3 ms con el mismo host, o sea la misma cifra que la base. **Conclusión de QA: es deriva del host/entorno (vsync, pantalla, estado de Windows), no regresión de código** (ni de la 15 a la 22 ni por la fuente). NFR-2 queda **Marginal (≤ 16)**, no «Falla»; el criterio v1-(7) «app p50 < 10 con holgura ≥ 1 ms» exige el parche vsync de FR-19 y hoy no se cumple en este equipo ni sin la 22.
- **NFR-1** (`startup.ps1`, 8 rondas × 5 arranques alternando HEAD/new = 40 por binario; `agm-none-startup-dev22-gate.json` y `…-{base,new}-r1..r8.json`): ventana p50 144,3 ms (HEAD) vs 151,2 ms (new); Δ mediana por ronda emparejada **+3,4 ms** (rondas limpias +1,9…+5,6; dos rondas contaminadas por el host dan −72/+52). Registro de Space Grotesk antes del primer frame: 0,4–0,7 ms (log); Nerd Font tras el primer frame: 6–9 ms en hilo de fondo. Δ < 10 ms y p50 ≪ 300 ms: **pasa**.
- **RAM** (`ram.ps1`, 1 terminal, 60 s de reposo, 2 rondas alternadas): Private WS 38,9 / 38,8 MB (HEAD) → 44,0 / 44,1 MB (new) = **+5,2 MB** (< tope NFR-10 +10 MB). Binario release 14 642 688 → 20 152 320 bytes (**+5,5 MB**).

**Decisión A10: la Nerd Font es la fuente del terminal** (latencia y NFR-1 dentro de la puerta). El fallback de Cascadia Mono queda activo ante cualquier fallo de registro.

### Re-pasada S45 (variante NL sin ligaduras, alto de celda 18 px)
Decisión de QA 22 aceptada: se sustituyen `JetBrainsMonoNerdFontMono-{Regular,Bold}` por `JetBrainsMonoNLNerdFontMono-{Regular,Bold}` del mismo release v3.5.1 (zip verificado contra el `SHA-256.txt` del release; SHA-256 de los TTF en `NOTICE.md`; familia por la tabla `name`: `JetBrainsMonoNL Nerd Font Mono`; OFL idéntica al `OFL.txt` del release; 2 × 2,5 MB, 0,16 MB menos que las anteriores). Binario release 14 642 688 → 20 038 144 B (**+5,4 MB**).
- **Sin ligaduras (captura `bench/results/dev22b-nl-18.png`):** `!=`, `>=`, `<=`, `->`, `=>`, `==`, `===`, `<!--`, `-->`, `::`, `|>`, `<->`, `++`, `www`, `||=` salen como caracteres sueltos en el terminal. El visor usa la misma familia (`terminal_family()`) y por tanto los mismos glifos NL; la captura del visor no se pudo hacer (ver informe del Dev: el primer plano pasó a Windows Terminal al arrancar con `--open` y la regla «si cambia el foco, se para» lo impidió).
- **Alto de celda:** la Nerd Font medía 19 px (39 filas). `measure()` usa ahora `text.terminal.line` = **18 px** (token del tema, 13/18 de `ux-direccion-visual.md`) en vez del alto natural de la fuente. En la misma ventana (1216×839): **141×42** (antes 141×39 con 19 px; Cascadia 145×44 con 17 px). La captura `dev22b-nl-18.png` (prompt Powerline con flechas `U+E0B0..E0B6`, iconos Nerd, cajas `┌─┬┐│├┼┘`, `░▒▓█▀▄▌▐`, acentos y `gjpqy`, subrayado) no muestra recortes de ascendentes/descendentes ni huecos entre filas Powerline con 18 px: no hace falta subir el mínimo. El cuerpo de la rejilla sigue en `FONT_SIZE` = 14 px (el 13 del token es de la UI; no se tocó el ancho de celda).
- **Puerta A10 corta** (host 8–16 %, un solo arnés a la vez; `bench/gate22.ps1 -Tag dev22b`): latencia `--bench latency`, n = 200 × 2 rondas alternadas Cascadia / NL / base (`agm-none-latency-dev22b-{cascadia,nerd,base}-r1..r2.json`; «nerd» = NL):

| Variante | app p50 r1 / r2 | app p95 r1 / r2 |
|---|---|---|
| Cascadia Mono | 11,45 / 11,46 ms | 12,02 / 11,67 ms |
| JetBrainsMonoNL Nerd Font Mono | 11,47 / 11,46 ms | 11,70 / 11,65 ms |
| Control (binario sin la story 22) | 11,44 / 11,50 ms | 11,85 / 11,97 ms |

  Δ app p50 NL − Cascadia = **+0,02 / −0,01 ms** (< 0,5 ms: **pasa**). NFR-1 (`startup`, 6 rondas × 5 arranques alternando base/new = 30 por binario; `agm-none-startup-dev22b-{base,new}-r1..r6.json`): ventana p50 144,7 ms (base) vs 149,9 ms (new): Δ pooled **+5,2 ms**, mediana de deltas por ronda **+5,1 ms** (rondas −2,7…+8,8): **pasa** (< 10). RAM (`ram.ps1`, 1 terminal, 60 s, 2 rondas; `agm-none-ram-1-dev22b-{base,new}-r1..r2.json`): Private WS 38,98 / 38,96 → 43,95 / 43,99 MB = **+5,0 MB** (< +10). Los JSON de la puerta original (`*-dev22-*`, incluidos los de RAM) están versionados en `bench/results/`.

