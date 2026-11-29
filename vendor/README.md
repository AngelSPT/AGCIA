# vendor/

## conpty/
`conpty.dll` y `OpenConsole.exe` empaquetados (story 04). Ver `conpty/*.nuspec`.

## gpui-pre-windows/ (parche S21, story 03)

- **Qué es:** copia de `gpui-pre-windows` **0.3.12** (backend Windows de `gpui-pre`, snapshot de Zed `d2a4fb6`),
  tal cual publicada en crates.io salvo el parche de abajo (sin `Cargo.lock`, que no se usa en una dependencia).
- **Licencia:** Apache-2.0, texto en `gpui-pre-windows/LICENSE-APACHE` (sin tocar); `cargo deny check licenses` sigue en verde.
- **Conexión:** `[patch.crates-io] gpui-pre-windows = { path = "vendor/gpui-pre-windows" }` en el `Cargo.toml` raíz.
  La versión (0.3.12) debe coincidir con la de `gpui-pre =0.3.12`.
- **Diff completo contra upstream:** `gpui-pre-windows-agm.patch` (8 ficheros + `external_drag.rs`, ~700 líneas; todo cambio lleva el comentario `AGM PATCH (S21)`).

### Qué se cambió y por qué

1. **El hilo `VSyncProvider` ya no corre a 165 Hz en reposo (CPU en reposo, NFR-6).**
   Upstream, ese hilo hace `DwmFlush()` + `RedrawWindow(RDW_INVALIDATE)` a cada vsync mientras la ventana es visible,
   despertando dos hilos ~165 veces por segundo aunque GPUI no tenga nada que dibujar (1,26–1,41 % de un núcleo con
   la máquina libre; el suelo del framework, ver `docs/spike-resultados.md`).
   GPUI ya expone el gancho de demanda: `PlatformWindow::frame_waker()` y `schedule_frame()` (el backend de Windows no los
   implementaba; los usan Wayland/macOS). Ahora:
   - `vsync.rs`: `VsyncGate` (Mutex<bool> + Condvar, global `VSYNC_GATE`). El hilo espera la demanda con timeout de 250 ms
     (solo para vigilar `stop` y la pérdida de dispositivo: ~4 despertares/s). Sin demanda no hay `DwmFlush` ni `RedrawWindow`.
   - `window.rs`: `frame_waker()` y `schedule_frame()` llaman a `VSYNC_GATE.wake()`.
   - `events.rs`: wake también (a) cuando un draw reentrante queda diferido (antes lo reintentaba el siguiente vsync) y
     (b) en `WM_POINTER` hit-test del touchpad y cuando DirectManipulation produce eventos (la inercia necesita `Update()` por frame).
   - `platform.rs`: el bucle consume la demanda; tras recuperar un dispositivo perdido fuerza un frame.
   Con demanda activa el comportamiento es el de upstream (mismo `DwmFlush`, `RedrawWindow`, `frame_signal`).
2. **Arranque (NFR-1): adaptador de menor consumo** (`directx_devices.rs`). Upstream usa `EnumAdapters(0)`, que en el portátil
   híbrido es la RTX 5070; crear su dispositivo D3D11 cuesta ~170–185 ms (carga del driver NVIDIA) frente a ~25 ms en la iGPU Intel.
   Se usa `EnumAdapterByGpuPreference(MINIMUM_POWER)` con el mismo bucle de reintento sobre los demás adaptadores.
   Variable `AGM_GPU=high` (alto rendimiento) o `AGM_GPU=default` (índice 0, como upstream) para volver al comportamiento anterior.
3. **Arranque: fuentes del sistema** (`direct_write.rs`): `GetSystemFontCollection(.., checkForUpdates = false)`; con `true`
   DirectWrite hace una comprobación de cambios que costaba ~60 ms (DirectWrite pasa de ~80 a ~20 ms).
   Efecto: una fuente instalada mientras la app corre no se ve hasta reiniciarla (el catálogo se lee al arrancar de todos modos).

### Parche story 36 (latencia de fotograma 1, `AGM PATCH (story 36)`) - ACEPTADO por medicion
`directx_renderer.rs` + `vsync.rs`: la cadena de intercambio se crea con `DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT`
(tambien en `ResizeBuffers`) y `SetMaximumFrameLatency(1)`. El hilo `VSyncProvider` (que ya espera a que GPUI pida frame, parche 1)
deja de hacer `DwmFlush` (esperar al SIGUIENTE vblank antes de pintar = de media medio intervalo de latencia) y espera, solo si
hay un `Present` pendiente de consumir (`PRESENT_PENDING`), al objeto de espera de la cadena (tope 50 ms; ventana oculta = nadie
consume fotogramas). En reposo el objeto esta senalado: el frame se pinta de inmediato y se presenta; con carga continua el ritmo
lo marca la salida real de cada fotograma y nunca hay mas de uno en cola. El vsync sigue siendo **bajo demanda** (la puerta
`VSYNC_GATE` no cambia). **Trampa:** el objeto de espera es un semaforo, cada espera consume una cuenta y solo un `Present` la
repone; esperar sin haber presentado lo agota y todas las esperas siguientes agotan el tiempo (primera version: 55 ms).
- **Limite al refresco (D1 de QA 36):** con carga continua (>= 3 liberaciones seguidas separadas < 2 intervalos) el hilo vuelve a `DwmFlush`: un fotograma por vblank (sin esto el terminal pintaba a ~370 fps con 180 Hz: +43 puntos de CPU). La tecla aislada y el primer frame tras reposo no esperan. Una primera version con umbral de 4 intervalos dejaba la latencia en 6,4 ms (los repintes que siguen a una tecla contaban como carga continua).
- `AGM_FLWAIT=0` desactiva el parche en tiempo de ejecucion (A/B con el mismo binario; sin el, cadena y `DwmFlush` como antes).
- Medidas (`bench/results/*dev36*`, docs/stories/36): NFR-2 app p50 12,3-12,5 ms (base) -> 0,67-1,0 ms; NFR-6 < 0,02 %; NFR-1 sin cambio.
- La metrica `app` del `--bench latency` termina al acabar el pintado, antes de `Present`: la ganancia real hasta la pantalla es
  quitar la espera previa al vblank (~medio intervalo, 2,8 ms a 180 Hz), no los 11,6 ms que sugiere la cifra.
- Riesgos: la puerta y el objeto de espera son globales (la ultima ventana creada manda; con varias ventanas en monitores distintos
  el ritmo lo marca la ultima); no se ha probado con ventana ocluida/minimizada mas alla del tope de 50 ms.
- Regenerar el parche tras rebasar: igual que arriba (el diff incluye ahora `directx_renderer.rs`).

### Parche story 38 (barra de título propia, `AGM PATCH (story 38)`) - un guardia
`events.rs::handle_hit_test_msg`: con `hide_title_bar` (barra propia), si el punto de `WM_NCHITTEST` queda fuera del cliente se devuelve `None`
(manda `DefWindowProc`: `HTLEFT`/`HTRIGHT`/`HTBOTTOM*`). Sin él, el área de control de ventana se calcula con la ÚLTIMA posición del ratón
que vio GPUI y el botón cerrar (pegado al borde derecho) devolvía `HTCLOSE` en el primer píxel del borde de redimensionado. El resto de
la barra usa la API ya existente (`appears_transparent`, `window_control_area`): ver `docs/architecture.md` §8.7. No toca vsync ni el
parche de la story 36. El `.patch` incluye ya este cambio.

### Parche story 49 (arrastrar hacia el Explorador, `AGM PATCH (story 49)`)
`external_drag.rs` (nuevo) + `window.rs` (`can_start_external_drag`/`start_external_drag`) + `events.rs` (`WM_GPUI_START_EXTERNAL_DRAG = WM_USER+11`)
+ `gpui_windows.rs` (`mod`). El core de GPUI ya define el protocolo de arrastre saliente; aqui se implementa el lado Windows: las rutas
se encolan y `DoDragDrop` (modal, `IDataObject` `CF_HDROP`, efecto COPIAR) corre al despachar el mensaje, nunca dentro de un manejador de
eventos; al volver se envia `FileDropEvent::Ended`. Al rebasar: si upstream ya implementa `start_external_drag` en Windows, quitar el parche.

### Cómo rebasar sobre una versión nueva de gpui-pre-windows
1. Copiar el crate nuevo a `vendor/gpui-pre-windows/` (desde `~/.cargo/registry/src/*/gpui-pre-windows-X.Y.Z`; borrar `Cargo.lock` y `.cargo-ok`).
2. Reaplicar: `cd vendor && patch -p1 < gpui-pre-windows-agm.patch` (si falla, aplicar a mano buscando `AGM PATCH`).
3. Subir la versión en `gpui = ...`/`gpui_platform = ...` del `Cargo.toml` raíz y regenerar `Cargo.lock`.
4. Regenerar el parche contra el crate nuevo (`diff -ru --exclude=Cargo.lock <upstream> gpui-pre-windows`) y reejecutar
   `bench/idle.ps1` (n=3) y `bench/startup.ps1`.
5. Si upstream ya implementa `frame_waker`/`schedule_frame` en Windows o desactiva el bucle en reposo, **quitar el parche 1**.
   Si cambia `begin_vsync_thread` el parche 1 no aplica: rehacerlo con la misma idea (esperar demanda antes de `wait_for_vsync`).

### Riesgos
- Cualquier fuente de repintado que no pase por `frame_waker`/`schedule_frame` (código nuevo de upstream o de la app que
  invalide la ventana con `RedrawWindow`/`InvalidateRect` propio) ya no será servida por el vsync: la ventana se quedaría sin repintar
  hasta el siguiente aviso. Se ha verificado: primer frame, redimensionado (incl. ráfagas), minimizar/restaurar. Sin verificar
  en este repo: inercia del touchpad (DirectManipulation) y animaciones continuas (usan `on_next_frame`, que sí despierta).
- La puerta es global (`static`): válida mientras haya una plataforma por proceso.
- `MINIMUM_POWER` renderiza en la iGPU: en un portátil con la pantalla en la dGPU, DWM copia entre adaptadores (coste mínimo para
  terminales); si una versión futura necesitara GPU potente, usar `AGM_GPU=high`.

### Parche story 10 (ventana en monitor con otro DPI)
`window.rs`: si `WindowParams::display_id` está fijado, `CreateWindowExW` crea la ventana dentro de ese monitor (en vez de
`CW_USEDEFAULT`, que la crea en el principal). Así `SetWindowPlacement` no cambia de DPI y Windows no reescala el tamaño
(+25 % de 96 a 120 dpi). Comentario `AGM PATCH (story 10)`.

### Parche story 87 / 87b (pánicos en tareas, `AGM PATCH (S87)` / `AGM PATCH story 87b`)
Un pánico no puede cruzar un `extern "system"` (aborta con 0xC0000409). `dispatcher.rs`: `catch_unwind` en `run_work_callback`/`run_timer_callback`
(S87) y en `execute_runnable` (87b, también cubre las tareas del hilo de UI que corre el WndProc); `window.rs`/`platform.rs`: `window_procedure`
envuelve `window_procedure_inner` y devuelve `DefWindowProcW` si hay pánico (red de seguridad para el resto de mensajes). El hook de `agm-core::diag`
ya dejó traza y aviso. Los guards de `RefCell`/`Mutex` se sueltan al desenrollar; tras `panic_task` la UI siguió respondiendo.
