# Decisión del spike (punto 8)

Fecha: 2026-11-18 · Autor: Architect (BMAD) · Fuentes: `docs/brief.md` §5, `docs/prd.md` §3, `docs/spike-resultados.md`, `spike/*/NOTAS.md`. Todas las cifras son p50 salvo indicación, en este PC (S1), build release.

**Limitaciones de las mediciones** (afectan a todo lo de abajo): n pequeños (5–10 en throughput/arranque/árbol; 3 repeticiones en RAM; **1 repetición** de idle); caché de archivos de Linux caliente (no hay root para enfriarla) y "frío" de arranque sin vaciar caché; la latencia es **interna** (tecla inyectada en la app, hasta el frame siguiente): no incluye GPU, `Present` ni DWM, y **no se midió latencia externa ni la de Windows Terminal**; WT no expone fps ni p99; sin GPU ni *wakeups* medidos; RAM de WSL (helper, tmux) fuera de las cifras de Windows.

## 1. NFR frente a candidatos

| NFR (Pasa / Marginal) | GPUI a (ConPTY) | GPUI b (helper) | Tauri a | WT (ref.) |
|---|---|---|---|---|
| NFR-1 arranque, primer frame UI (< 300 / ≤ 500 ms) | **Marginal** 448 | **Marginal** 320 | **Falla** 838 (ventana vacía 136) | Marginal 478 (ventana útil) |
| NFR-2 latencia interna, bash (< 10 / ≤ 16 ms) | Pasa 8,8 | Pasa 9,0 | Pasa 6,7 | n/m |
| NFR-2 latencia interna, `claude` | Marginal 13,8 | Marginal 13,3 (a/b empate, n=600) | Marginal 13,1 | n/m |
| NFR-3 recorrido completo interno (≤ 30 / ≤ 50 ms) | Pasa 13,8 (p95 18,8) | Pasa 13,3 (p95 16,4) | Pasa 13,1 (p95 16,3) | n/m |
| NFR-4 RAM, 10 term. con `claude` (< 150 / ≤ 250 MB) | Pasa 93,8 | Pasa 29,4 (sin RAM Linux del helper) | **Marginal** 180,6 | 83,5 |
| NFR-5 scroll masivo (≥ 60 fps, p99 < 16,7 ms) | Pasa en fps (149–173); p99 17,6 ms en `cat` sin tmux = marginal | Pasa (p99 7,8–10,0; el p95 de los p99 roza 18,6) | fps 90–120; p99 33 ms en `seq` sin tmux: no pasa; `cat` 3,1× más lento que WT | `cat` 1,64 s (sin fps) |
| NFR-6 CPU en reposo (< 1 / ≤ 3 % de un núcleo; n=1) | Pasa 0,75 (p95 1,50) | Pasa 0,90 (p95 1,98) | Pasa 0,23 | 0,04 |
| NFR-7 restauración, 10 paneles (< 2 s) | Pasa 0,68 s | Pasa 0,33 s | no medido | n/m |
| Corrección §4 PRD | Autotest 10/10 + visual OK | Ídem | Visual OK; autotest no portado | n/m |

Notas: en NFR-5 el brief solo define "marginal" por fps (30–60), no por p99; los casos con fps alto y p99 sobre 16,7 ms los trato como marginales, no como falla, salvo Tauri `seq` (33 ms, 75 ms en p95), que lo dejo como "no pasa" sin forzar categoría. La CPU de GPUI supera el 1 % en ventanas de 10 s (p95 1,5–2,0 %). Con tmux el cuello es tmux (≈ 6,4 s por 100 MB en todos).

## 2. Aplicación literal de las reglas del brief §5

- **Regla (i)**: F1 (GPUI) no tiene ningún "Falla" (NFR-1 marginal; NFR-2/5 marginales en casos concretos; resto pasa) y la corrección está completa en las dos rutas (autotest + verificación visual de `claude`, con y sin tmux). **F1 es elegible como destino.** Reservas: teclas muertas arregladas y verificadas por inyección, pendientes del visto bueno manual; IME CJK sin verificar (§4).
- **Regla (ii)**: no se activa. F1 no falla en RAM/arranque/fps, así que no hay que preguntar por Tauri. Para el registro, Tauri sí falla NFR-1 (838 ms), es marginal en NFR-4 y queda tras GPUI y WT en throughput.
- **Regla (iii)**: la ruta b "gana claramente" si su latencia p50 es ≥ 30 % o ≥ 10 ms menor. Medido con n = 600 por ruta en `claude`: b − a = +0,3 ms p50 (+2,2 %; IC 95 % −0,003…+0,58), sin diferencia significativa. **No gana; el ayudante-dueño-de-PTYs (FR-18) queda en v2 por esta regla.**

**Stack elegido: Rust + GPUI (`gpui-pre` fijado) + `alacritty_terminal`, núcleo sin UI, ayudante Linux en WSL.** Tauri se conserva solo como plan de entrega si fallara el gate de teclas muertas (§4). WPF sigue como reserva sin construir.

## 3. Ruta PTY: combinación

**Decisión: MVP con ruta (a) ConPTY + `wsl.exe` + tmux (`-L agm`) para los terminales; el ayudante entra en v1 solo para árbol, git, inotify y hooks (FR-11); el cambio de los terminales a la ruta (b) (FR-18) se decide en la fase de arquitectura con la interfaz `PtyIo` ya abstraída.** Ponderación:

| Factor | Dato | Peso en la decisión |
|---|---|---|
| Latencia | Empate (a/b +2 %, no significativo) | No decide |
| Arranque | b ≈ 130 ms antes (320 vs 448 ms; ConPTY síncrono en el hilo de UI, hipótesis no aislada y arreglable creando las PTY en segundo plano) | Favorece b, pero a es corregible |
| Throughput sin tmux | b +36 % en `cat` (1,24 vs 1,94 s), +15 % en `seq` | Con tmux desaparece (≈ 6,4 s en ambas). Como tmux es obligatorio (persistencia), el uso real es el caso con tmux |
| RAM | b 29 MB vs a 94 MB, pero la de b no cuenta el helper/PTYs en WSL (RSS no medido) | Ambas pasan NFR-4; no decide |
| Persistencia | Fase cero (FR-1…3, P4): tmux sobrevive al cierre y se reengancha en las dos rutas; (b) lanza `tmux attach` dentro de una PTY del helper | Neutral, pero exige tmux en ambas |
| Árbol de archivos | Helper 19,4 ms vs ≈ 4 s por UNC (≈ 200×); inotify 0,66 ms | **Decisivo: el helper es necesario en v1 de todos modos** |
| Riesgo ConPTY (R2) | Cuelgues al cerrar no observados (cierre limpio en 3/3); UTF-8 partido no visto | No hay evidencia que fuerce a b |

Razón: el único dato que *exige* helper es el árbol; para los terminales la ruta (a) cumple todos los NFR y mantiene el MVP simple (sin protocolo de PTYs que depurar). Como el helper existirá en v1 y la diferencia de coste de b será pequeña, **la arquitectura puede adelantar FR-18 si NFR-1 lo necesita**: es la única métrica donde b ayuda de forma material (320 vs 448 ms).

## 4. Riesgos abiertos

| Riesgo | Mitigación | ¿Bloquea el MVP? |
|---|---|---|
| **CPU en reposo de GPUI**: hilo `VSyncProvider` de `gpui-pre-windows` (DwmFlush + `RDW_INVALIDATE` ≈ 165 Hz), 0 paints en reposo; 0,75–0,90 % de un núcleo, p95 1,5–2,0 %; n=1; causa inferida, no probada sin el bucle | Repetir `idle.ps1` (≥ 3) y medir GPU/*wakeups*; vendorizar y parchear el crate de plataforma para no invalidar sin frame pedido, o reportar upstream; el % del sistema es < 0,05 % | No (pasa), pero NFR-6 puede degradarse al añadir UI; vigilar |
| **NFR-1 marginal** (320–448 ms; ≈ 290 ms son GPUI/DirectX antes del primer render) | PTY en segundo plano (quita ≈ 100–130 ms de a); ruta b si hace falta; ventana con fondo inmediato; medir "frío" real tras reinicio | No (marginal = aceptable por regla (i)); a mejorar en v2 |
| **IME y teclas muertas** (arreglado y verificado por inyección el 2026-11-19): el prototipo no tenía `InputHandler` y perdía el carácter compuesto que Windows entrega por `WM_CHAR`. Ahora `TermView` implementa `EntityInputHandler` y lo registra en cada paint; `on_key_down` solo atiende teclas especiales y atajos. Con teclado español inyectado por `SendInput` (scancodes), llegan a la PTY `´a`→`á`, `´e`→`é`, `ñ`, `¨u`→`ü`, `^a`→`â`, `´`+espacio→`´` en las rutas a y b, con y sin tmux, sin duplicados ni pérdidas. **No verificado**: la composición IME real (CJK; solo existe el código) y la prueba a mano dentro de `claude` | Repetir a mano la prueba de §5 en la caja de `claude` (comandos en `docs/spike-resultados.md` §2); el IME CJK es secundario | **El gate de teclas muertas queda superado por inyección; falta el visto bueno manual del usuario**, no hace falta Tauri |
| **Madurez y licencia de GPUI fuera de Zed**: `gpui-pre` 0.3.12 es un espejo fijado con `=`; API inestable; no se verificó la licencia en el spike (el terminal de Zed es GPL: no copiarlo) | Fijar versión, núcleo sin UI (R1), revisar `LICENSE` del espejo y de `gpui-component`/tty7/Runner/termy antes de reutilizar; plan B iced/WPF; control Tauri | No, pero la revisión de licencias es previa a copiar código |
| **Verificaciones manuales pendientes** (IME, teclas muertas, parpadeo en vivo) y mediciones no hechas (latencia externa/WT, RSS del helper, árbol con caché fría, arranque en frío real, 6 `claude` muertos → relanzar) | §5; el resto en la fase de arquitectura/stories como criterios de aceptación | Solo teclas muertas (gate); el resto no |

## 5. Verificación manual antes de cerrar la decisión

1. **Teclas muertas en español** (`´`+`a`, `´`+`e`, `~`+`n`, `^`, `¨`) en la caja de `claude` en `spike-gpui` (rutas a y b) y en `spike-tauri`. **Arreglo hecho y verificado por inyección (2026-11-19; ver §4)**; **Verificado a mano por el usuario (2026-11-19)** en la caja de `claude` con su teclado (latinoamericano, incl. AltGr: `~`, `@`, `{}`): ✅. Gate superado.
2. **Parpadeo en vivo**: respuesta larga en streaming a pantalla completa y arrastrando el borde. **Verificado a mano por el usuario (2026-11-19): sin parpadeo ni artefactos ✅.** Decisión cerrada.
3. IME CJK (no cambia la decisión; el usuario escribe en español).

## 6. Siguientes pasos en el ciclo AGF

Ejecutar `phase-gate.sh arquitectura` y arrancar la fase de arquitectura (Architect, subagente, ≤ ~2 páginas). Decisiones del spike que pasan a ella:
- Stack GPUI + `alacritty_terminal`, versión fijada; núcleo sin UI + capa gráfica.
- Interfaz `PtyIo` con ConPTY (MVP) y helper (v1/v2); criterio para adelantar FR-18 (NFR-1).
- Helper desde v1: protocolo binario, `ListTree`/`Watch`, suscribir solo los directorios que lista `ignore`; hooks/estado.
- `InputHandler` (teclas muertas/IME) como story previa y gate hacia Tauri.
- PTY ConPTY en segundo plano; caché por fila sucia en el pintado; parche o aviso upstream del vsync.
- Revisión de licencias; checklist PRD §4 como aceptación; adaptar NFR-3 (la latencia externa se descartó por decisión S11).
- Mantener el código del spike como referencia, no como base.
