# Resultados de cierre de v1.6 (story 97)

2026-11-29, máquina de destino (S1). **Base = v1.5** (master `65bf709`; release compilado desde ese commit con `git archive`, **no** el ejecutable instalado; sin LTO) frente a **v1.6** (HEAD de la rama de la 97 = master `b92b40d` + esta story). Una única copia de compilación de Windows (`C:\Users\angel\dev\agm-dev97`, borrada al final), binarios copiados a `%TEMP%\agm-d97-{base,new,hooks,v14,ex}` y ejecutados desde ahí, **alternados** (base/nuevo/base/nuevo…). Estado, `LOCALAPPDATA` y sockets tmux propios (`agm-d97-*`); nunca el estado ni las sesiones del usuario.

| Binario | Qué es | Se usa para |
|---|---|---|
| `base` | v1.5 release (`65bf709`), con el bench incluido (en v1.5 no era `test-hooks`) | comparador de todo |
| `new` | v1.6 release **puro** (`cargo build --release -p agm-app`) | NFR-1/4/6/7/10, FR-73 (CPU, RAM), FR-32 |
| `hooks` | v1.6 release `--features test-hooks` | NFR-2 y NFR-5 (desde FR-79 el bench solo existe aquí, R67), FR-71 (`AGM_TEST_PROBE_DELAY_MS`), E3, D3 |
| `v14` | v1.4 release (`2a8689b`) | tercer comparador de NFR-2 (deuda D1 de v1.5) |
| `s97_cierre.exe` | ejemplo de `agm-core` (`--release --features test-hooks`) | FR-72 (árbol de 50 000) y FR-73 (lock, historial) sin GUI |

**Helper (B3, FR-80: antes de cualquier cifra).** Reinstalado con `scripts/install-helper.sh` **antes de medir**; copia de seguridad del anterior en `~/.local/bin/agm-helper.pre-v1-6-2026-11-29` (sha256 `d7f3f08d…`). Instalado: `agm-helper 0.1.0 (proto 1)`, sha256 `d05e55fb…`. Handshake real (`Hello`): `features = [read_file, write_file, fsops, git, agents, usage, tmux, stat, tree_depth, hooks_busy]`; el anterior **no** declaraba `tree_depth` (`[read_file, write_file, fsops, git, agents, usage, tmux, stat, hooks_busy]`). Como los release sin `test-hooks` ignoran `AGM_HELPER_BIN`, **base y nuevo usaron el mismo helper instalado (el nuevo, con `tree_depth`)**: a diferencia de v1.5 (helper antiguo) la comparación ya es limpia. No se tocó `~/.claude/settings.json` ni se reinstalaron hooks (el handshake de comprobación mostró «ya hay otro receptor de hooks»: es el del usuario, no se le quitó).

**Desviaciones declaradas** (decididas por el Dev, sin preguntar):
1. **Sin `claude` real** (consume la cuota del usuario). Los escenarios de 6 y 10 paneles usan el sustituto `bench/dev97-claude-stub.sh` (imita un TUI ocioso de Claude Code: pegado entre corchetes, informes de foco, marco con prompt y después solo duerme; el proceso se llama `claude`, así que `mvp.ps1` lo cuenta; el estado de prueba lo lanza con `env PATH=/tmp/agm-d97/bin:$PATH claude`). Consecuencias: NFR-4/6/7 miden el coste de AGCIA y de su árbol de procesos con un panel ocioso, sin el arranque pesado de un `claude` real (que vive en WSL, fuera del árbol) y sin su salida; la recuperación tras `kill-server` se midió igual (`recreadas=10/10`) pero con el sustituto (sin el aviso de 1,5 s de `claude --continue` real).
2. **NFR-2 y NFR-5 con el binario `test-hooks`** (R67): el bench ya no existe en el release puro; `new` se verificó sin símbolos de bench (§1, R67).
3. **`START_POOL` revertido a 10** (R64; ver §1, NFR-7). Es el único cambio de producto de la story (una constante y su comentario).
4. **Host muy ocupado y distinto del de la 83.** El usuario trabajaba (varias aplicaciones de escritorio suyas; en WSL un `next-server` al ~88 % de un núcleo y 3–5 `claude` suyos). Carga de CPU de Windows registrada antes de cada ronda en `bench/results/v1-6/logs/*.log` (0–76 %, típica 15–35 %; WSL `loadavg` 0,1–9,9). **Los valores absolutos de hoy NO son comparables con `docs/v1-5-resultados.md`** (por ejemplo, la v1.5 tarda hoy 1,1 s en abrir la ventana y no 0,28 s): el veredicto es siempre **frente a la v1.5 medida hoy, alternada**, con las cifras del 28-11 solo como referencia. «Frío real» no medido (sin reinicio, igual que en todas las versiones; checklist A).
5. **Muestras** (el «n=10» de la story se cumple donde el arnés lo permite): NFR-1 10 arranques templados × 4 rondas (40 por variante); NFR-2 `n=200` × 10 rondas × 3 versiones (2 000 muestras por versión; las rondas pares con el orden invertido); NFR-4 5 instantáneas × 4 rondas; NFR-5 `n=3` × 3 rondas; NFR-6 5 min × 3 rondas (el arnés usa 3, como en la 83); NFR-7 5 reaperturas × 4 rondas (+ 2 × 4 de la serie de `START_POOL`).

## 1. NFR antes (v1.5) / después (v1.6)

| NFR | Objetivo | v1.5 (base, hoy) | v1.6 (hoy) | Veredicto | JSON |
|---|---|---|---|---|---|
| NFR-1 arranque, 3 pestañas/10 paneles, 10 templados × 4 rondas alternadas («ventana visible que responde») | < 300 ms p50 | p50 por ronda 1117 / 1029 / 1642 / 762 → mediana de las 40 muestras **1103 ms** (ready 1259; 1.er fotograma desde CreateProcess 1234) | 538 / 609 / 805 / 925 → mediana **708 ms** (ready 822; fotograma 797) | **No peor: −36 %** frente a la v1.5 de hoy. **Absoluto NO cumple hoy** (708 y 1103 ms ≫ 300 ms) por el host; en la 83 (host más tranquilo) fue 281,6 ms. Con la ventana de `--open` ×3 sin estado (FR-71) la ventana sale a 416–439 ms | `agm-none-startup-d97-{base,new}-r{1..4}-mvp10` |
| NFR-2 latencia (`--bench latency`, n=200 × 10 rondas × 3 versiones alternadas; «total» p50) | < 10 ms | v1.4: **1,69** (mediana de rondas; 1,729 sobre las 2 000 muestras) · v1.5: **1,71** (1,705) | v1.6 (`hooks`): **1,86** (1,812) | **Pasa** (1,9 ms ≪ 10). v1.6 +0,15 ms (+9 %) frente a la v1.5 y parte app +0,07 ms (+6 %): dentro del ruido (cada versión varía 1,5–3,1 ms entre rondas por el host) y con el bench de `test-hooks` en el camino de `paint`. p99: 7,2 / 7,4 / 9,4 ms | `agm-none-latency-d97l3-{v14,v15,v16}-r{1..10}` |
| NFR-6 CPU reposo, 6 paneles, 5 min, n=3 alternado | < 1 % de núcleo | media 0,177 / 0,182 / 0,161 % (p95 0,52 / 0,39 / 0,39) | 0,130 / 0,166 / 0,156 % (p95 0,40 / 0,43 / 0,44) | **Pasa**; sin diferencia (−0,02 puntos). Hoy unas 5–8 veces la cifra de la 83 (0,02–0,04 %) en **las dos** variantes: es el árbol de procesos con el host ocupado, no la app. **0 wakeups extra:** `renders`/`wakeups` constantes en las 20 últimas segundos de las 6 corridas; y en el reposo de 3 min de §2.3 (6 terminales + árbol + editor): **0 renders y 0 wakeups** | `agm-none-idle-d97-{base,new}-r{1..3}-claude6-run1`, `agm-none-idle-s75bars-*`, `logs/idle.log` |
| NFR-4 RAM 10 paneles (Private WS, 60 s × 5 instantáneas × 4 rondas) | < 150 MB | 215,9 / 215,5 / 215,8 / 215,3 → **215,6 MB** | 217,6 / 217,1 / 216,9 / 217,3 → **217,2 MB** | **Marginal (absoluto)**, igual que v1.3–v1.5 (197,1 MB en la 83; hoy más con el host y 56 procesos). Ver deuda «NFR-4» (§5): `agcia.exe` son 70 MB; el resto es el árbol `wsl.exe`/`wslhost`/`OpenConsole`/`conhost` | `agm-none-ram-10-d97-{base,new}-r{1..4}-mvp10` |
| NFR-10 RAM frente a v1.5, mismos paneles | no subir > 10 MB | — | **+1,6 MB** (`agcia.exe` 69,0 → 70,5 MB) | **Pasa** | ídem |
| NFR-7 restauración de 10 paneles (5 reaperturas × 4 rondas; 20 muestras por variante) | < 2 s | p50 por ronda 3558 / 3183 / 2879 / 3128; **mediana 3246 ms** (recuperación tras `kill-server` 2890 ms de media) | **con `START_POOL=4` (el de la 95):** mediana 3566 (nfr) y 3438 (serie `pool`); **con `START_POOL=10`:** p50 por ronda 2831 / 4900 / 3214 / 2751, **mediana 2998 ms** | **Marginal, no cumple < 2 s hoy (host)**; **sin regresión con `START_POOL=10` (−8 %)**, **con regresión con 4 (+6…+10 %; +0,45 s frente a 10)**. R64: el valor por defecto **vuelve a 10** (única modificación de producto de esta story). Tampoco se cumple la alternativa de FR-74 AC3 «mejora ≥ 15 % sobre 2,3 s» (−8 %) → ver E1 en §5 | `agm-none-restore-d97-{base,new,pool4,pool10}-r{1..4}` |
| NFR-5 salida masiva con tmux (`cat` 100 MB y `seq`, n=3 × 3 rondas, `hooks` frente a v1.5) | ≥ 60 fps y p99 de frame < 16,7 ms | cat 120,1 / 120,2 / 106,8* fps (p99 9,9 / 9,6 / 26,1* ms; 8,4 / 8,8 / 1,1* MB/s); seq 120,4 / 120,2 / 109,9 fps (p99 9,9 / 10,8 / 14,1 ms) | cat 114,7 / 119,3 / 119,7 fps (p99 9,5 / 11,9 / 15,0 ms; 9,3 / 6,2 / 8,8 MB/s); seq 119,5 / 118,0 / 119,8 fps (p99 9,9 / 14,7 / 9,9 ms) | **Pasa y sin cambio** (cat: medianas 120,1 → 119,3 fps, p99 9,9 → 11,9 ms). \*La ronda 3 de la **base** coincide con `loadavg` de WSL de 9,9 (otra tarea del usuario): muestra del host, del lado v1.5. Hoy los fps topan en ~120 (en la 83, ~145): las dos variantes igual | `agm-none-throughput-{cat,seq}-tmux-d97-{base,hooks}-r{1..3}` |
| FR-32 sin consolas (`noconsole.ps1`, 30 s; `hooks` + copia aislada del helper) | 0 ventanas | — | cold **0**, killhelper **0** (helper relanzado 2 veces), 0 ajenas | **Pasa** | `noconsole-d97-{cold,killhelper}` |
| R67 el release puro no contiene símbolos de bench | — | `AGM_TEST_` 0; `agcia --bench throughput` **1** (v1.5 llevaba el bench en el release) | `new`: `AGM_TEST_` **0**, `--bench throughput` **0**; `hooks`: 7 y 1 | **Pasa** (`strings`/`grep -c`) | — |
| FR-74 AC1 tamaño con LTO | no empeorar | `agcia.exe` 27 515 392 B (26,2 MiB) | `new` 25 960 960 B (24,8 MiB; PDB aparte de 56,9 MB junto al `.exe`) | **Pasa: −5,7 %** del `.exe`. Compilación release del `.exe` final: 4 min 40 s (LTO fina + `codegen-units=1`); arranque no peor (NFR-1) | — |

## 2. Cifras de FR-71…74 (los AC con número)

### 2.1 FR-71 — apertura asíncrona (`bench/dev97-open.ps1`, `bench/dev97-opendbg.ps1`)
- **AC2 (ventana antes de resolver rutas):** `--open` con 3 rutas WSL, ventana visible que responde (n=6 cada una): **v1.5** (resuelve con `wsl.exe` **antes** de la ventana) p50 **1336 ms** (frío 1484); **v1.6 con el sondeo simulado lento de 2 s** (`AGM_TEST_PROBE_DELAY_MS`) p50 **416 ms**; v1.6 sin retardo **439 ms** (dos arranques templados de 732 y 955 ms por el host). La ventana ya no depende del WSL y el primer frame no empeora (NFR-1).
- **AC1 (UI responde con `wsl.exe` lento):** con la app abierta, el paso `open:<ruta>` con **2 s de sondeo simulado** y un ping de UI (`SendMessageTimeout WM_NULL`, ~cada 4 ms, ≈ 560 pings por rep): **0 pings > 16 ms durante la espera del sondeo**, p99 1,9–3,3 ms en las 3 reps. Los únicos pings > 16 ms son **posteriores** a completarse la apertura (primera pintura de la terminal de la pestaña nueva, ~0,7–0,9 s después: 420 y 395 ms en 2 de 3 reps, 32 ms en la otra; en 8 aperturas más con el arnés de depuración: 1 de 5 con retardo —472 ms— y 1 de 3 sin retardo —363 ms—; en total 5 de 14 aperturas con algún ping > 16 ms, 4 de ellas de ≈ 0,4 s). Sin retardo: máximo 4,5–12,1 ms, 0 pings > 16 ms. **Pasa AC1 para la espera**; el parón puntual de ~0,4 s al pintar por primera vez la terminal nueva es una observación (§5, O-97-1).
- **AC3 (ruta inexistente → error, no «abriendo…» eterno) y AC4 (≤ 1 `wsl.exe` por apertura):** tests y QA 94 (no se repiten aquí).

### 2.2 FR-72 — árbol WSL incremental (`s97_cierre tree`, 50 000 entradas, 100 carpetas × 499, evento aislado en `d50`, 20 eventos por prueba × 2)
| | helper nuevo (`tree_depth`, relista solo la carpeta) | helper anterior (relista completa, como v1.5) |
|---|---|---|
| listado inicial | 48–50 ms | 74–77 ms |
| **relistado del hilo del árbol por evento** | **2,5 ms** | 49,8–49,9 ms |
| evento → snapshot en la UI (`since_event_ms`) p50 / p95 | **43,3 / 44,1 ms** | 90,4–90,8 / 94,5–97,1 ms |
| `TreeModel::set_entries` (rebuild en el hilo de UI) con **todo expandido (50 000 filas)** p50 / p95 / máx | **3,61 / 4,33 / 4,46 ms** | 3,86–3,88 / 4,44–4,54 / 4,46–4,57 ms |
| `set_entries` con el árbol colapsado (100 filas) p50 | 0,70 ms | 0,76–0,82 ms |
| contadores en 20 eventos | `relist_calls`=20 (1 por evento), `snapshot_clones`=20 (1 copia profunda por refresco, en el hilo del árbol, no en la UI) | `relist_calls`=20, `snapshot_clones`=0 (relista completa) |
**Pasa AC2:** reconstrucción en la UI **3,6 ms < 5 ms** (peor caso: las 50 000 filas visibles); el trabajo restante de la UI por snapshot (pintado/reconciliar selección) no se mide sin GUI: **«total < 20 ms» no medido de punta a punta**; lo medido (rebuild + `Arc`) es ≤ 4,6 ms. El empalme reduce el trabajo del hilo del árbol de 50 ms a 2,5 ms por evento y el tiempo evento→pantalla a la mitad. (El rebuild de v1.5 con `String` por fila no se midió: su código ya no existe; el helper antiguo solo reproduce su relista completa.)

### 2.3 FR-73 — pintado y estado del terminal
- **AC3 (6 terminales con salida continua; `dev97-v13.ps1 -What bars`, 1 pestaña con 6 bash sobre tmux + árbol + editor, helper nuevo, 60 s de `date` cada 0,1 s por terminal, 2 rondas alternadas):**

| | CPU de la app (% de un núcleo) | renders en 50 s | wakeups en 50 s | tmux server | calma posterior (60 s) |
|---|---|---|---|---|---|
| v1.5 (base) | **26,67** y **46,54** | 2602 y 2959 | 5301 y 4679 | 0,42 / 0,83 % | 0/0 y 41/39 |
| v1.6 | **12,35** y **10,30** (media 11,3) | **1269 y 1073** | **0 y 0** | 0,27 / 0,37 % | 0/0 y 0/0 |

El CPU baja **−14 a −36 puntos (−54 %/−78 %)**: sin los despertares de movimiento de la barra (wakeups 0) las barras no se encienden y apagan con la salida (D1 v1.3: +7,5 puntos). La referencia literal «D1 v1.3 − 5 pt» = ≤ 10,98 % **se cumple en una de las dos rondas (10,30) y en la media queda en 11,3 %**: el host de hoy hace ~1,7× más caro el mismo trabajo (la v1.3 midió 15,98 % en la 75 y la v1.5 hoy 26,7–46,5 %), así que el criterio se da por **cumplido en relativo (−14 puntos ≫ −5) y marginal en absoluto**. Captura: `bench/results/v1-6/dev97-bars-new-r1.png` (el parpadeo no se aprecia en una captura estática: el indicador medido es «0 wakeups, renders a la mitad»; checklist D).
- **AC4 (RAM por panel con tmux):** `dev97-ramhist.ps1` (6 paneles tras `seq 1 40000` en cada uno): v1.5 +0,5 / +1,1 / +0,5 MB (0,1–0,2 MB/panel) y v1.6 +0,7 / +1,2 / +0,6 MB: **sin diferencia y sin crecimiento en ninguna**. Causa: **bajo tmux la terminal está en la pantalla alterna**, donde alacritty no guarda historial (v1.5 tampoco lo llenaba): la premisa «P8 libera 10 000 líneas por panel» no se daba en la práctica. **Medido a nivel de rejilla** (`s97_cierre hist`, pantalla principal que desplaza 40 000 líneas de 200 columnas): historial por defecto (v1.5) **+49,7 MB por panel** (55,4 MB frente a 5,7 MB de la rejilla vacía), historial 0 (v1.6 con tmux) **+0,0 MB**: el equivalente a 10 000 líneas (≈ 49,7 MB a 200 columnas) queda **garantizado como techo** aunque ningún flujo con tmux lo alcance hoy. AC4 se da por **cumplido a nivel de rejilla y sin efecto medible en la práctica** (§5, O-97-3).
- **AC5 (lock del `paint`):** `s97_cierre lock 100 9` (lector de 100 MB en trozos de 64 KiB al ritmo del `cat` real, 9 MB/s; «paint» simulado a 144 fps tomando el `Mutex` del `TermState`; n≈1 540 pasadas, 3 repeticiones): espera p50 **0,000 ms**, **p99 0,32–0,33 ms**, p99,9 0,38–0,43 ms, máx. 0,41–0,63 ms; retención máxima del lector por trozo (contador de la 91) **0,31–0,46 ms**. **Pasa (< 1 ms p99).** Prueba de estrés sin pausa (lector a 163 MB/s, ~20× la PTY real): el `Mutex` de `std` no es justo y el «paint» espera p50 18 ms / p99 76 ms (n=21): no alcanzable con la PTY real (NFR-5: 7–9 MB/s) pero queda anotado (§5, O-97-2). **`cat` de 100 MB:** p99 de frame 9,5–15,0 ms < 16,7 ms (NFR-5, §1).

### 2.4 FR-74 — compilación y arranque
(a) LTO fina: `.exe` −5,7 % y arranque no peor (§1). (b) arranque escalonado: ver NFR-7 y R64 (§1): la cola con `START_POOL=4` **empeora NFR-7** y por eso el defecto vuelve a 10 (con ≤ 10 paneles arrancan todos a la vez, como antes de la 95; la pestaña activa sigue siendo la primera de la fila; `AGM_START_POOL=<n>` queda para experimentar). (c) menores: tests (QA 92).

## 3. `scripts/check.sh` y calidad
CHECK_PLACEHOLDER

## 4. FR-71…80: estado de cada AC
Leyenda: **OK medido** = cifra de esta story; **OK QA** = verificado en el informe QA indicado (sin mediciones allí, S84); **manual** = no verificable sin el usuario (`docs/checklist-manual.md`).

| FR | AC | Estado |
|---|---|---|
| FR-71 (94) | (1) UI < 16 ms con `wsl.exe` lento | **OK medido** (§2.1: 0 pings > 16 ms en la espera); parón puntual ~0,4 s al pintar la terminal nueva: O-97-1 |
| | (2) `--open` ×3: ventana antes de resolver; primer frame no empeora | **OK medido** (416–439 ms frente a 1336 ms) |
| | (3) ruta inexistente → error, no «abriendo…» eterno | **OK QA 94** (aspecto: manual) |
| | (4) ≤ 1 `wsl.exe` por apertura | **OK QA 94** (test con doble) |
| FR-72 (88) | (1) un evento en `a/b` solo relista `a/b` | **OK QA 88**; **OK medido** (§2.2: `relist_calls` = 1 por evento, 2,5 ms) |
| | (2) 50 000 entradas: evento aislado < 20 ms (rebuild < 5 ms) | **OK medido** el rebuild (3,6 ms); el total de punta a punta **no medido** sin GUI (§2.2) |
| | (3) contadores sin regresión de FR-58…64 | **OK QA 88** |
| | (4) resultado idéntico a la relista completa | **OK QA 88** (test aleatorio y con eventos reales; D1 corregido) |
| FR-73 (89, 91) | (1) 0 llamadas a `shape_line` con 0 filas sucias; (2) `build_row` lineal | **OK QA 89** (tests de `plan_shape` y `build_row`) |
| | (3) 6 terminales con salida: barra sin parpadeo, CPU ≤ D1 − 5 pt | **OK medido en relativo** (−14 puntos; 0 wakeups; absoluto 10,3–12,4 % frente a ≤ 10,98 %); **ausencia de parpadeo a ojo: manual** (checklist D) |
| | (4) RAM por panel con tmux baja ≥ 10 000 líneas | **Sin efecto medible en la práctica** (pantalla alterna); **OK a nivel de rejilla** (§2.3, O-97-3) |
| | (5) `cat` 100 MB p99 < 16,7 ms y lock del paint < 1 ms p99 | **OK medido** (9,5–15,0 ms; lock p99 0,33 ms) |
| FR-74 (92, 95) | (1) release produce binario y PDB; tamaño y arranque no empeoran | **OK medido** (−5,7 %; PDB 56,9 MB; NFR-1 mejor) |
| | (2) los 4 `catch_unwind` capturan | **OK QA 92** |
| | (3) pestaña activa con prompt antes; NFR-7 < 2 s o −15 % sobre 2,3 s | **NO**: NFR-7 = 3,0 s hoy (host), −8 % frente a v1.5 con `START_POOL=10`; con 4 era peor; «activa primero» **OK QA 95**; E1 abierto |
| | (4) Enter/pegar en 50 000 líneas no reconstruye el `WrapMap` | **OK QA 92** (contador) |
| FR-75 (90, 91), FR-76 (87), FR-77 (91, 93), FR-78 (84), FR-79 (85, 86) | sus AC | **OK QA 84–93** (sin NFR por story); condiciones manuales en `docs/checklist-manual.md` (A–E) |
| FR-80 (97) | NFR-1/2/4/5/6/7/10 «Pasa» o no peor que v1.5, n=10 | §1: **no peor** en todos (NFR-1 −36 %, NFR-2 +0,15 ms dentro del ruido, NFR-4/10 +1,6 MB, NFR-5 igual, NFR-6 −0,02 pt, NFR-7 −8 % con 10); **«Pasa» absoluto** en NFR-2, NFR-5, NFR-6, NFR-10; **Marginal/no cumple hoy** NFR-1 (host), NFR-4 y NFR-7 |
| | idle 5 min con 6 paneles: 0 wakeups extra | **OK medido** (§1 NFR-6 y §2.3; con sustituto de `claude`) |
| | `docs/v1-6-resultados.md` con cada deuda cerrada/justificada | **OK** (§5) |
| | `scripts/check.sh` verde | ver §3 |
| | README de stories sin «pendiente» para entregadas; `agm-qa03` | **OK** (`docs/stories/README.md`; la carpeta literal vacía `C:\Users\angel\dev\agm-qa03` estaba en la **raíz del repo principal** y se eliminó con `find -type d -empty -delete`; la ruta real de Windows no existía) |

## 5. Deuda: cerrada, justificada, abierta

**Deuda que pedía FR-80**
- **D1 v1.5 — NFR-2 +0,24 ms (bisecar 80–82): CERRADA, no reproducida.** Con v1.4, v1.5 y v1.6 alternadas hoy (10 rondas × 200, orden invertido en las pares): v1.4 **1,729 ms** y v1.5 **1,705 ms** (2 000 muestras cada una; medianas de rondas 1,69 y 1,71): **la v1.5 no es más lenta que la v1.4**. El +0,24 de la 83 era ruido del host (su serie 1, host al 22 %, v1.5 siempre segunda). No hace falta bisecar 80–82. v1.6 +0,15 ms sobre v1.5 (ver NFR-2).
- **E3 v1.4 — parón al mover 2 000 en Windows: CERRADA, no reproducida.** `dev97-v14.ps1 -What opswin` (hooks, 2 000 archivos de `src` a `dest` en NTFS, selección con `Mayús+clic`, ping de UI cada ms): 2 repeticiones, ping máximo **12,4 y 10,6 ms**, **0 pings > 50 ms**, 2000 movidos (4,7 y 4,6 s), `src`/`dest` = 0/2000 al final (v1.4 vio 93 ms una vez y 975 ms en la 1.ª ventana).
- **E4 v1.4 — Papelera con 2 000: NO MEDIDA, justificada.** El arnés no puede borrar a la Papelera sin llenar la del usuario (y vaciar solo lo propio exigiría tocar la suya); el borrado definitivo de 2 000 (WSL) ya se midió en la 79. Pasa al checklist (E): una carpeta de prueba con ~2 000 archivos `agm-…`.
- **D3 v1.3 — RAM tras cerrar una imagen grande: JUSTIFICADA (reproducida, acotada).** `dev97-v13.ps1 -What img` (hooks, imagen de 100 MP desde WSL, 6 ciclos abrir/cerrar): línea base 181,8 MB privados / 62,2 MB de GPU compartida; tras el 1.er cierre +124 MB, tras el 2.º **+247 MB y plano** (428,5 MB privados y 307,5 MB de GPU idénticos en los ciclos 2–6), pico con la imagen abierta 808,6 MB; carga 983 ms, ping de UI 0,2 ms. **Idéntico a v1.3** (+247 MB): lo retiene el controlador D3D11 (staging + textura reciclable; QA 74), no crece con más ciclos y no afecta a ningún NFR (las imágenes no forman parte de los escenarios). Mitigación disponible si molesta: bajar `TEX_MAX_PIXELS` 32 → 16 MP (la mitad de retención, menos nitidez al 100 %); no se aplica aquí (cambio de producto).
- **NFR-4 ~197 MB (Marginal): JUSTIFICADA.** Hoy 215,6 MB (v1.5) y 217,2 MB (v1.6) con el host cargado (+1,6 MB). Desglose de la v1.6 (`by_process`): `agcia.exe` **70,5 MB** privados; el resto es del árbol de procesos por panel que cuenta NFR-4 y que AGCIA no controla: `wsl.exe` ×22 (~64 MB), `wslhost.exe` ×11 (~37 MB), `OpenConsole.exe` ×10 (~32 MB), `conhost.exe` ×12 (~13 MB). Ni la LTO ni las 14 stories de v1.6 lo cambian (+1,6 MB). Aceptado como «Marginal» (≤ 250 MB de tolerancia), como en v1.3–v1.5.
- **E1 NFR-7 (v1.5): ABIERTA (Marginal).** Hoy 3,0 s con `START_POOL=10` y 3,25 s en la v1.5 (host ocupado); nunca < 2 s desde la 75 (1,34 s) con el host quieto. **R64 aplicado:** el escalonado con pool de 4 la empeoraba (+0,45 s); se vuelve a 10. Sigue pendiente investigarlo como regresión de entorno (WSL/Windows, antivirus, versión de `claude`), no de código; **con el sustituto de `claude`** (sin su arranque) tampoco baja de 3 s hoy, lo que apunta al host.
- **B3 (cifras con helper antiguo): CERRADA** en esta story: helper reinstalado antes de medir (cabecera).

**Observaciones nuevas de la 97** (no se arreglan aquí; pueden volver como story si el orquestador lo decide)
- **O-97-1 (baja):** parón puntual de ~0,4 s de la UI al pintar por primera vez la terminal de una pestaña recién abierta (≈ 0,7–0,9 s tras completarse la apertura; 4 de 14 aperturas medidas: 420, 395, 472 y 363 ms, más una de 32 ms; no ocurre durante la espera del sondeo ni en todas). Mismo orden que el de «contenido visible» de la terminal nueva (1,0 s). Investigar con el log (`bench/dev97-opendbg.ps1`).
- **O-97-2 (informativa):** el `Mutex` de `TermState` es `std::sync::Mutex` (+ `lock_ok`), no `parking_lot` (S253): sin pausa del lector, el «paint» espera p99 76 ms; con el ritmo real (9 MB/s) p99 0,33 ms. Si algún día la PTY fuese ≥ 50× más rápida, `parking_lot::Mutex` con `lock_fair` o lecturas con ceder.
- **O-97-3 (informativa):** `scrolling_history = 0` con tmux (P8) no tiene efecto de RAM medible porque bajo tmux la terminal vive en la pantalla alterna; se mantiene (es inofensivo y acota el peor caso en 49,7 MB por panel si algún flujo sale de la pantalla alterna).
- **O-97-4 (baja, de la 95):** con `START_POOL=4` NFR-7 empeora: el escalonado solo es útil si el arranque de los paneles es el cuello de botella de la CPU (no lo es en este host). Ver R64.
- **O-97-5 (build):** `cargo build -p agm-core` aislado en Windows no compila (según el compilador, `SHELLEXECUTEINFOW` exige la feature `Win32_System_Registry` de `windows`, que `agm-core` no declara —la usa `openwith.rs`, story 98—; se salva al compilar con `-p agm-app` por la unificación de features). Fuera de `check.sh` (usa el workspace); corregir con la feature en `crates/agm-core/Cargo.toml`.

**Heredado y no resuelto aquí (se recoge en `docs/checklist-manual.md`)**: toda la lista manual de v1–v1.6 (incluida la prueba del clic en toast, que decide la story 96), D1/D2 de v1.5 (cursor de mano), D4 cabecera de imagen estrecha, helper lento en real, DPI ≠ 100 %, `wsl --shutdown`/frío real, y las condiciones de QA 84–98 y 87b.

## 6. Limpieza
Borrados al terminar: `C:\Users\angel\dev\agm-dev97` (copia de compilación con su `target\`), `%TEMP%\agm-d97-*` (ejecutables base/nuevo/hooks/v14, el ejemplo, estados, logs y sondas), `/tmp/agm-d97*` (estado de prueba, helper aislado, sustituto de `claude`, fixtures), los servidores tmux de prueba (`agm-d97-*`, siempre con `-L`) y el `target/` del worktree. La instalación del usuario (`AppData\Local\Programs\AGCIA`, su `agcia.exe`, su `state.json`, `~/.claude*`) y sus sesiones tmux **no se tocaron**; solo se reinstaló su `~/.local/bin/agm-helper` (con copia de seguridad `agm-helper.pre-v1-6-2026-11-29`, que se conserva). No se abrió ninguna aplicación del usuario (ni Bloc de notas), no se cerró ninguna ventana ajena, no se usó el portapapeles ni se borró ningún temporal ajeno (solo rutas con mi nombre `agm-d97*` y `agm-dev97`). Carpeta vacía `agm-qa03`: eliminada en la raíz del repo principal.

## 7. Checklist manual para el usuario
El checklist **único y vivo** es ahora **`docs/checklist-manual.md`** (reúne v1–v1.6 y las condiciones de QA 84–98/87b); ya no se repite por versión. Lo que decide algo o es nuevo en v1.6, en este orden:
1. **Clic en el toast** (sección A): con la build `test-hooks` y `AGM_TEST_SCRIPT=toast:0`, clic en el banner y en el centro de notificaciones; si **no** enfoca la sesión, hay que abrir la story 96 (`agcia://`).
2. **Reinicio con Alt+F4 y `state.json` real** (B): pestañas y layout se conservan; y «abriendo…»/error de apertura (aspecto, Reintentar/Cerrar).
3. **«Abrir con» junto a los bordes** (E): submenú junto al borde derecho/inferior, foco del árbol tras cancelar, Fotos con un `.png` de WSL.
4. **Barra sin parpadeo con salida continua** y combinantes/CJK con la fuente real (D); **modo copia + «ls»** y cierre con PTY atascada (C).
5. Primero reinstalar el helper (ya hecho en esta máquina) y `agcia.exe` (lo hará el orquestador con permiso).
