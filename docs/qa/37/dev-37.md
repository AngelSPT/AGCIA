# Dev 37 — Cierre de v1 (NFR y capturas)

Rama `worktree-agent-a8d0e2d25601851bd` (parte de master 3477cf0). Cifras y veredictos: `docs/v1-resultados.md`. Copia de compilación `C:\Users\angel\dev\dev37` (AGM_WIN_DST fijado), borrada al final.

## Hecho
1. **Compilación Windows** release con y sin `test-hooks` (el de ganchos solo para capturas; las mediciones usan el release sin ganchos).
2. **`scripts/check.sh` completo: OK** a la 2.ª (`docs/qa/37/check-resumen.txt`). La 1.ª falló en `agf::el_estado_real_del_repo`: el test exigía `pendiente >= 1 && en_progreso >= 1` en el `PROJECT-STATE.md` real del repo y ya no hay ninguna story en curso (y al cerrar la 37 tampoco habrá pendientes); ahora solo exige `completada > 20` (cambio de test, no de producto). `cargo.exe test --workspace --exclude agm-helper` en Windows: todo verde, incluido `wsl_hostile` 11/11 (59,6 s). `cargo clippy`: sin errores; solo avisos de estilo ya conocidos (8 en agm-core, más tipos complejos/transmute en agm-ui/app; `-D warnings` sigue fallando, ajeno a v1 → D3 de QA 38).
3. **NFR**: ver tabla del doc. NFR-1, NFR-6, NFR-7, NFR-2, NFR-8, NFR-9 pasan; NFR-4/NFR-10 **fallaron** al principio (145,2 MB, +25,8 MB frente al MVP de la misma sesión) y se corrigieron (125,6 MB, +6,1 MB).
4. **Capturas**: 15 en `docs/qa/37/` (`bench/cap37.ps1` + `bench/cap37.sh`, PrintWindow, helper AISLADO con HOME falso y un `claude` de mentira para no listar sesiones reales; sin entrada física; sin estado ni sockets reales).
5. **`docs/v1-resultados.md`** y esta nota.

## Cambios de código
- `crates/agm-core/src/agf.rs` (solo test): ver 2.
- `crates/agm-ui/src/window_frame.rs`: el glifo de **cerrar** de la barra de título propia pasa de `paint_path` (trazo) a texto «×» (`text.xl`, peso `text.base`). Motivo: el primer `paint_path` de la ventana toca las texturas MSAA de rutas del renderizador (tamaño de ventana) y sube ~21 MB el Private WS (NFR-10). Medido 1 panel: master 77,2 MB → 56,0 con el arreglo (55,4 con `AGM_TITLEBAR=native`). Otros botones sin cambios (quads). Efecto visual: × algo más pequeña y fina → revisión de QA/usuario. Alternativa si no gusta: parchear el renderizador de `vendor/gpui-pre-windows` para crear las texturas de rutas bajo demanda.
- Harness nuevo: `bench/cierre37.ps1`, `bench/cap37.ps1`, `bench/cap37.sh`.

## Observaciones
- **Deriva del host en RAM**: el binario del MVP mide hoy 119,5 MB con el mismo escenario que el 20-11 dio 111,8 (wsl.exe +4,6 MB, ~+3 MB resto). Contra el JSON antiguo v1 sale +13,8 MB; contra el MVP de la misma sesión +6,1. El doc lo cita con las dos referencias; si el orquestador exige el JSON antiguo estricto, NFR-10 queda en «Marginal» (125,6 < 150 absoluto).
- Del resto de crecimiento tras el arreglo (1 panel, app 33,6 → 40,8 MB): ~+6 MB entre las stories 36 y 31 (helper adicional para hooks/panel: 11 procesos frente a 6 con 1 panel) y fuentes (story 22, +5). No es accionable en esta story.
- `scripts/sync-win.sh` usa `rsync --delete`: borra cualquier carpeta extra de `AGM_WIN_DST` (bin/, bisecciones); por eso tras la primera sincronización copié los ficheros cambiados a mano.
- `bench/idle24.ps1` imprime «story 24» en las `notes` del JSON (texto fijo del script); los JSON `agm-none-idle-v1fix-claude6-run*` son de esta story.
- Un compilado en árbol distinto sobre el mismo `CARGO_TARGET_DIR` falla (E0027/E0425: las crates del workspace comparten metadatos por ruta relativa): para la bisección usé un `target-*` por árbol.
- El escenario 07 de capturas dispara un toast real de Windows («Error … otro2», AUMID de AGCIA) en el escritorio del usuario; no hay otro efecto.
- `claude` real en las 10 + 6 sesiones de medición: comprobado que `~/.claude.json` no recibió entradas de `/tmp/v1m/*` ni `/tmp/dev24i/*` (no hizo falta limpiarlo).

## Limpieza
Ver el último apartado del informe del Dev (confirmación en la entrega).
