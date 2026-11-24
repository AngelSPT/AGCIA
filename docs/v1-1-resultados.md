# Resultados de cierre de v1.1 (story 50)

2026-11-24, máquina de destino (S1). **Base = v1** (`cd98107`, build release) frente a **v1.1** (rama de la 50 = master `a751406` + merge de la rama `qa48` + deudas de la 50), builds **release sin ganchos de test**, cada uno en su propia copia de Windows (`dev50`, `dev50base`, ambas borradas al final), binarios **alternados** (base/nuevo/base/nuevo…). Estado, sockets tmux (`dev50m`, `dev24i`, `dev39t`) y `LOCALAPPDATA` de prueba; `claude` real. Host: escritorio desbloqueado, sin entrada durante las mediciones, **otra ventana en primer plano** (la de `agcia` no estaba delante), carga de CPU del host 0–28 % (anotada por bloque en los JSON/log). Scripts: `bench/gate38.ps1` (latencia), `bench/cierre37.ps1` (mvp/NFR-7, startup, ram, idle con 6 `claude`), `bench/noconsole.ps1`. JSON en `bench/results/*dev50*` y `noconsole-dev50-*`.

> Defecto de integración hallado: la rama `qa48` (QA 48 + fix `98ab957` de D1) **no estaba fusionada en master** aunque la 48 figuraba completada; se fusionó en la rama de la 50 (merge limpio) para poder hacer el e2e de D1.

## 1. NFR antes (v1) / después (v1.1)

| NFR | Objetivo | v1 (base, hoy) | v1.1 (hoy) | Estado | JSON |
|---|---|---|---|---|---|
| NFR-1 arranque, 3 pestañas/10 paneles `claude`, 10 templados × 4 rondas alternadas | < 300 ms p50 | p50 por ronda 183,7 / 160,9 / 206,8 / 197,1 → media **187,1** (p95 214–253) | 214,1 / 195,1 / 180,9 / 189,3 → media **194,9** (p95 229–252) | **Pasa** (Δ +7,8 ms = ruido: las rondas se solapan) | `agm-none-startup-dev50-{base,new}-r{1..4}-mvp10` |
| NFR-2 latencia app (`--bench latency`, n=200 × 5, ventana NO delante) | < 10 ms | p50 0,852 / 0,858 / 0,807 / 0,837 (r2–r5; r1 = 35,3 ms es el primer arranque tras compilar, disco frío, descartado) → **0,839** | 0,841 / 0,878 / 0,806 / 0,877 / 0,870 → **0,854** | **Pasa**. **D5 no persiste**: Δ +0,015 ms (el +0,6 ms de la 45 era deriva del host); no hizo falta bisecar 46472dd/44/46 | `agm-none-latency-dev50-{base,new}-r{1..5}` |
| NFR-6 CPU reposo, 6 `claude`, 5 min, n=3 alternado | < 1 % de núcleo | 0,068 / 0,052 / 0,068 % | **0,016 / 0,026 / 0,016 %** (`wakeups=0` en las 3 tandas) | **Pasa** (mejor que v1) | `agm-none-idle-dev50-{base,new}-r{1..3}-claude6-run1` |
| NFR-4 RAM 10 paneles `claude` (Private WS, 60 s, 56 procesos) × 2 | < 150 MB | 196,7 / 196,5 MB | 195,2 / 195,1 MB | **Marginal (absoluto): 195 MB**. No es regresión: ambos binarios dan ~196 hoy; el cierre de v1 midió 125,6 (23-nov). La deriva del host (procesos `wsl`/`claude` actuales) suma ~70 MB al **mismo** binario v1 | `agm-none-ram-10-dev50-{base,new}-r{1,2}-mvp10` |
| NFR-10 RAM frente a v1, mismos paneles | no subir > 10 MB | — | **−1,4 MB** frente al binario v1 de la misma sesión | **Pasa** | ídem |
| NFR-7 restauración de 10 paneles (5 reaperturas + `kill-server`) | < 2 s | p50 **1361** / p95 1469; tras `kill-server` 1451 ms, 10/10 con `claude` | p50 **1386** / p95 1423; tras `kill-server` 1289 ms, 10/10 con `claude`, mismos PID | **Pasa** (+25 ms) | `agm-none-restore-dev50-{base,new}` |
| FR-32 sin consolas (`noconsole.ps1`, 30 s) | 0 ventanas | — | cold **0**, killhelper (reenganche) **0**, 0 ajenas | **Pasa** (`wsl --shutdown` real: manual, ver §4) | `noconsole-dev50-{cold,killhelper}` |
| Árbol WSL 21 k (regresión ≤ 10 %) | ≤ +10 % | — | **No medido** (no hay script de listado en bench/ y S84 pide solo los NFR citados); la 39 midió +5 ms, la 35/36 siguen sin regresión de CPU | Pendiente | — |

Sin migración de estado: `state.json` v3; el mismo estado de 10 paneles abrió con el binario v1 y con v1.1 alternativamente (56 procesos en ambos).

## 2. FR-27…35 por story

| FR | Story | Resultado | Evidencia |
|---|---|---|---|
| FR-27 terminal nueva = shell; claude solo con «Abrir Claude aquí» | 40 (+41 S82) | OK; e2e A–D y PID iguales | `docs/qa/40.md`, `docs/qa/41.md` |
| FR-28 lista de terminales, «+», cierre confirmado (S42) | 41, 42 | OK; clic físico real, 15 terminales, «×» solo con proceso ≠ shell; D1 baja (etiquetas no se renumeran) decide usuario | `docs/qa/41.md`, `docs/qa/42.md` |
| FR-29/30 menú Archivo, recientes y favoritos | 43, 44 | OK; e2e44 56/0 con ratón y teclado reales. Pista engañosa `Ctrl+Shift+O` quitada (50) | `docs/qa/43.md`, `docs/qa/44.md` |
| FR-31 insignia con elipsis, FR-32 sin consola, FR-33 orden carpetas-primero | 39 | OK (consola 2 → 0; ver §1) | `docs/qa/39.md` |
| FR-34 sesiones externas operables, sin obsoletas | 45, 45b (S83) | OK; caducidad 120 s sin sondeo | `docs/qa/45.md`, `docs/qa/45b.md` |
| FR-35 operaciones de archivo del árbol | 46, 47 | OK: crate `agm-fsops`, atajos, menú, DnD interno, pegar W↔L, cancelación 2,5 GB sin temporales | `docs/qa/46.md`, `docs/qa/47.md` |
| FR-35 portapapeles de Windows y drop externo | 48 | OK; e2e 31/31; **D1 (cortar WSL→Windows con enlaces borraba el origen) corregido y verificado en la app real (e2e S de la 50, 4/4)** | `docs/qa/48.md`, `docs/qa/50/S-symlink-corte.png` |
| FR-35 arrastre hacia el Explorador | 49 | VIABLE, e2e real 23/23; D1 menor corregido en la 50 | `docs/qa/49.md` |

## 3. Defectos y backlog abiertos
- **Corregidos en la 50:** QA 49 D1 (`external_drag::take()` si falla `PostMessageW`; `vendor/gpui-pre-windows-agm.patch` regenerado), QA 44 D1/D2, QA 39 D2 (test `no_console_window` ya no corta en `#[cfg(test)]` sangrado y detecta alias `use … Command as X`).
- **Backlog (no hecho, menor):** nombre de sesión truncado en la tarjeta degradada (QA 45b; requiere ver el ancho real del Panel); QA 41 obs. `remember_detached` solo en memoria; QA 43 D3 test `dead_pane` intermitente 2/6; QA 44 D3 paleta `>` exige árbol visible; QA 42 D1/O1/O2; QA 48 D2/D3 (informativos); QA 47 D1 camino asíncrono real solo por test unitario; árbol WSL 21 k sin remedir; Mayús al soltar no mueve (vendor); un elemento por arrastre hacia fuera.
- **NFR-4 absoluto Marginal (195 MB)** con 10 `claude` reales hoy, sin diferencia frente a v1; si se quiere cerrar, rehacer la medición con el host recién reiniciado.

## 4. Checklist manual para el usuario
1. **Reinstalar el helper** con `scripts/install-helper.sh` (el instalado no declara `fsops`: sin él el árbol muestra el aviso de reinstalar y no hay copiar/mover/eliminar en WSL ni pegar W↔L). Luego `agm-helper install-hooks` si no están, y comprobar `.bak` y 9 eventos `# agm-managed`.
2. `wsl --shutdown` real: cada pestaña vuelve con `claude --continue` **sin ventanas de consola** (FR-32, mirando la pantalla) y el tooltip de la insignia a la vista.
3. Teclado/ratón reales: `Alt+F`/readline en el terminal, `Ctrl+Shift+O` abre el menú Archivo, selector nativo «Abrir carpeta…» (cancelar, elegir nueva y ya abierta), `Ctrl+Shift+L` Abrir Claude aquí, `Ctrl+Shift+X` cerrar con confirmación.
4. Explorador de Windows y VS Code: copiar en el árbol → pegar en el Explorador; arrastrar del árbol a una carpeta del Explorador y a VS Code (solo probado con el Explorador); soltar archivos del Explorador en el árbol; Esc a mitad de un arrastre.
5. Cortar en el árbol WSL una carpeta con enlaces y pegarla en Windows: debe decir «…el origen se conserva».
6. DPI ≠ 100 % (125–200 % y mixto), Snap Layouts/Win+Flechas, barra de título propia (arrastre, doble clic, cursores de borde, Narrador) y el aspecto de la «×».
7. Sesión externa real (`alicia-agent`): fila operable, «sin confirmar», Descartar; toast con clic con la app al fondo (heredado de v1 §4.4).
8. Aprobar visualmente las capturas de `docs/qa/` (31–49) con el criterio «limpio, elegante, software/IA/desarrollo».
