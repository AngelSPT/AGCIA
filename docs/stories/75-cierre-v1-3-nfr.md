# 75 — Cierre de v1.3: NFR y checklist manual
**Objetivo:** Única story con mediciones de v1.3: no regresión frente a v1.2, 0 wakeups con barras en reposo, RAM al abrir/cerrar imágenes, manual completo y checklist manual.
**Cubre:** FR-57 (y FR-51…56).
**Referencias:** architecture §11.5 (R37, R38, R39, R41), §11.7; S84, S148.
**Dependencias:** 69–74.
**Paralelizable con:** — (ola 4).
**Archivos a tocar:** `bench/*`, `docs/v1-3-resultados.md` (nuevo), `docs/manual-usuario.md`, `crates/agm-core/src/shortcuts.rs`, `PROJECT-STATE.md`, `docs/stories/README.md`
**Alcance — incluye:**
- NFR-1/2/4/6/7/10 con el harness de `bench/` frente a `docs/v1-2-resultados.md` (binarios base v1.2/nuevo v1.3 alternados, ventana activa).
- Idle de 5 min con 6 terminales, árbol y visor con barras visibles y atenuadas: CPU < 1 % y wakeups ≈ v1.2 (0 por el fundido, S148); salida masiva (NFR-5) con la barra de terminal activa; consultas de tmux en reposo = 0 y ≤ 1 cada 2 s con salida continua (R37).
- RAM al abrir/cerrar imágenes: 100 MP (si supera el presupuesto, bajar la constante a 64 MP, R38) y 30 MB; 50 ciclos abrir/cerrar sin subida sostenida de NFR-4 (> 10 MB); latencia de carga de 50 MB por el helper y su efecto sobre árbol/git (R39).
- Manual (`docs/manual-usuario.md`) completo: barras de desplazamiento (comportamiento, arrastre, canal, terminal y modo copia) y visor de imágenes (formatos, límites, zoom, atajos); revisar el registro `agm-core::shortcuts` para que coincida con el manual (test de sincronía de la story 67 en verde) y añadir cualquier atajo faltante.
- `docs/v1-3-resultados.md`: tabla v1.2 vs v1.3, estado de cada AC de FR-51…57 con evidencia o «manual pendiente», deuda residual y checklist manual del usuario (barra en árbol, editor con wrap, manual y panel de uso; barra en terminal con `claude` real, maximizado y divididos, modo copia y Recuperar; abrir cada formato de imagen, imagen grande, corrupta y SVG; zoom y desplazamiento; sobrescribir y borrar una imagen abierta; divisores, arrastre de archivos y vista previa intactos).
- Actualizar `PROJECT-STATE.md` y deuda residual en `docs/stories/README.md`.
**No incluye:** funcionalidad nueva (los defectos encontrados vuelven como story).

**Riesgos técnicos que Dev y QA deben cubrir**
1. Medir con base/nuevo alternados; frío real solo si el usuario lo permite.
2. Wakeups por temporizadores del fundido o consultas de tmux en reposo (R37, R41; **Windows real**).
3. Presupuesto de RAM de la decodificación de 100 MP (R38).
4. Limpieza de residuos de Windows tras cada medición (CLAUDE.md).

**Criterios de aceptación**
- Given los benchmarks, Then NFR-1 < 300 ms, NFR-2 < 10 ms, NFR-6 < 1 %, NFR-7 < 2 s y NFR-4 < 150 MB con 10 terminales (o «Marginal»), sin empeorar > 10 % ni > 10 MB frente a v1.2 (FR-57).
- Given idle de 5 min con 6 terminales, árbol y visor con barras visibles/atenuadas, Then CPU < 1 % y wakeups ≈ v1.2; 0 consultas de tmux en reposo (FR-57 AC).
- Given una imagen de 100 MP y una de 30 MB, Then se abre sin congelar la UI (o se rechaza con mensaje si excede el límite) y al cerrar la RAM vuelve a la línea base ±10 MB; abrir/cerrar 50 veces no sube NFR-4 de forma sostenida.
- Given salida masiva con la barra de terminal activa, Then NFR-5 no baja de objetivo.
- Given el manual y `agm-core::shortcuts`, Then el manual documenta barras e imágenes, el registro incluye los atajos del visor de imagen y el test de sincronía pasa.
- Given `docs/v1-3-resultados.md`, Then cada AC de FR-51…57 aparece con evidencia o «manual pendiente» y contiene el checklist manual del usuario.
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y los pares de contraste de `agm-theme` (NFR-8) si se añaden tokens.
- Given que termina cada prueba/compilación en Windows, Then se borran la copia de `scripts/sync-win.sh`, sus `target\`, ejecutables, capturas/logs sueltos y `%TEMP%\agm-*` (CLAUDE.md); tras fusionar se borra el `target/` del worktree WSL.
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas. QA FOCALIZADO (S84): diff + tests de los crates tocados + solo los criterios de riesgo no verificados por Dev; SIN mediciones NFR ni repetir el e2e del Dev (las mide la story 75). QA valida contra el PRD §2d y architecture §11, no solo que funcione.
**Notas de arquitectura:** §11.5, §11.7, R37–R39, R41.

## 🔗 Relacionado
[[66-cierre-v1-2-nfr]] · [[72-barra-terminal]] · [[74-visor-imagenes-ui]] · `docs/prd.md` §2d · `docs/architecture.md` §11
