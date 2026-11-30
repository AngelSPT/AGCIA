# Story 122 — Investigación: caída (0xc000041d) o cuelgue con 6 paneles

## Causa raíz
**Desbordamiento de pila (`0xc00000fd`, STATUS_STACK_OVERFLOW) en el hilo principal (UI) durante `render`/layout**, dentro del WndProc. La pila del hilo principal de un `.exe` MSVC es de **1 MB** por defecto. El pintado de GPUI (`request_layout`/`prepaint`/`paint`) recorre de forma recursiva el árbol de elementos de la ventana, y `panes::node` añade una recursión por nivel de división. En el build `dev` (sin optimizar, marcos de pila enormes; `__chkstk` aparece en la cima de la traza) con 6 paneles la pila se agota. Windows no deja «morir» limpiamente el callback: la caída se ve como `0xc000041d` (STATUS_FATAL_USER_CALLBACK_EXCEPTION) o, si el desbordamiento ocurre cuando ya hay una excepción en curso/ventana de guardia, como cuelgue (la ventana no responde a `SendMessageTimeout`).

No hay pánico de Rust (por eso `agm.log` no tenía nada del panic hook): es una excepción nativa. Para verla se añadió un manejador vectorizado de excepciones (`agm_core::diag::install_seh_logger`) que vuelca en `agm.log` toda excepción 0xC… con su traza. Evidencia (build `dev` de master `8aadc3e`, 6 paneles):

```
EXCEPCION nativa 0xc00000fd en 0x7ff664fb8ab7 hilo=ThreadId(1)
   8: __chkstk
   9: agm_ui::panes::node           panes.rs:320
  10: agm_ui::panes::node           panes.rs:457
  11..14: agm_ui::panes::node       panes.rs:460 (x4)
  15: agm_ui::panes::render_panes   panes.rs:297
  16: agm_ui::tabs::render::...::render
  17-..: gpui::view / element / div request_layout (~120 marcos más)
```
Con 10 paneles el desbordamiento ocurre en `panes::zoom_controls` / `leaf`: no es un marco concreto sino la profundidad total.

## Commit que lo introdujo
**Ninguno concreto**: es una condición latente del build `dev` (1 MB de pila). La bisección con builds `dev` (`bench/dev122-panes.ps1`, 6 paneles, 5 repeticiones, mismo `--cmd bash`) da **5/5 caídas** en el merge de la 97 (`2408d66`), tras la 99 (`18d8d38`) y en master (`8aadc3e`); la medición de la 97 (10 paneles sin caídas el 2026-11-30) se hizo con el binario **release**, cuyos marcos son mucho menores. Comprobado: el build **release** de master (`8aadc3e`, sin el arreglo) con 10 paneles x 5 repeticiones: **5/5 vivo y responde**. Por tanto no es una regresión de 99/102/104/105 (ni de las demás); QA 105 la vio porque usa el build debug `test-hooks`.

## Corrección
1. `crates/agm-app/build.rs`: `cargo:rustc-link-arg-bins=/STACK:16777216` (MSVC) reserva 16 MB de pila para el hilo principal (solo espacio de direcciones; se compromete bajo demanda). Es la corrección de fondo: la profundidad del árbol de elementos depende de GPUI y del número de paneles.
2. `crates/agm-ui/src/panes.rs`: el cuerpo de la hoja sale de `node` a `leaf` (`#[inline(never)]`), así el marco que se repite por cada nivel de división ya no incluye los temporales del constructor de la cabecera del panel. Reduce el consumo de pila por nivel.
3. Diagnóstico permanente: `agm_core::diag::install_seh_logger` (solo Windows) deja en `agm.log` la excepción nativa y su traza en el momento de lanzarse. No sustituye a nada: un desbordamiento de pila no se puede capturar con `catch_unwind`, así que no se añadió ningún `catch_unwind` en el WndProc.

## Pruebas
- `bench/dev122-panes.ps1 -Exe <agcia.exe test-hooks> -Panes N -Reps R [-Pace ms]`: abre N paneles con `split:h/v` (`AGM_TEST_SCRIPT`, `--cmd bash`, estado y `LOCALAPPDATA` temporales, socket `s122`), espera y comprueba que el proceso sigue vivo y que la ventana responde (`SendMessageTimeout`); sale 1 si alguna repetición cae o cuelga.
- Antes (build `dev`, master): 6 paneles → 5/5 caídas (`0xc000041d`); 10 paneles → 2/5 cuelgues + caídas.
- Después (build `dev`, con el arreglo): **10 paneles × 5: OK 5/5**, 0 excepciones nativas en `agm.log`.
- Un test unitario del fallo no es viable (requiere el render real de GPUI en el hilo principal con la pila del ejecutable; los hilos de test tienen 2 MB y otra configuración). El guion de Windows es la prueba de regresión.

## Limpieza
Borrados `C:\Users\angel\dev\agm-dev122` (con `target\`), `%TEMP%\agm-dev122logs`, `%TEMP%\agm-dev122run`, servidor tmux `s122`, `/tmp/s122scene` y `target/` del worktree. No se configuró WER ni depurador.
