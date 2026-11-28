# 83 — Cierre de v1.5: NFR y checklist manual
**Objetivo:** Única story con mediciones de v1.5: no regresión frente a v1.4, cero coste en reposo, coste de detección acotado, manual y atajos completos, y checklist manual del usuario. Incluye repetir NFR-7 con el host en reposo (deuda E1 de la 79).
**Cubre:** FR-70 (y FR-65…69).
**Referencias:** architecture §13.6, R48–R56; S84, S190.
**Dependencias:** 80, 81, 82.
**Paralelizable con:** — (ola 3).
**Archivos a tocar:** `bench/*` (script de enlaces nuevo), `docs/v1-5-resultados.md` (nuevo), `docs/manual-usuario.md`, `crates/agm-core/src/shortcuts.rs` (solo atajos faltantes), `PROJECT-STATE.md`, `docs/stories/README.md`.
**Alcance — incluye:**
- NFR-1/2/4/6/7/10 con el harness de `bench/` frente a `docs/v1-4-resultados.md` (y `v1-3`), binarios base v1.4/nuevo v1.5 alternados, ventana activa.
- **NFR-7 repetido con el host en reposo** (10 paneles; E1 de la 79: 2,23 s en v1.3 y v1.4, 1,34 s en la 75), sin otras cargas, con cifras y condición del host.
- Idle de 5 min con 6 terminales: CPU < 1 % y **0 wakeups/temporizadores nuevos** frente a v1.4 (FR-70 AC1), con y sin terminales.
- Salida continua (`cat` grande, NFR-5) sin Ctrl: coste idéntico a v1.4 dentro del ruido (FR-70 AC2); sin escaneo de pantalla por frame ni por salida de la PTY.
- Coste de detección con Ctrl+mover sobre una fila de 500 columnas (y 4 filas unidas): < 1 ms sin contar el FS (FR-70 AC3), con micro-benchmark o contador interno temporal; 1 comprobación de existencia en vuelo por panel con barrido rápido del ratón (FR-70 AC4). Latencia de teclado/ratón sin cambio (NFR-2).
- Manual (`docs/manual-usuario.md`): Ctrl+clic, formatos reconocidos, solo se enlaza lo que existe, destinos (archivo/imagen/carpeta/URL/fuera de proyecto), wrap, OSC 8 y requisito de tmux ≥ 3.4 con servidor nuevo, degradación con helper antiguo (reinstalar con `install-helper.sh`: sin `~` y más lento), límites (rutas con espacios solo entrecomilladas, sin Ctrl+Mayús ni menú); revisar `agm-core::shortcuts` (test de sincronía en verde).
- `docs/v1-5-resultados.md`: tabla v1.4 vs v1.5, estado de cada AC de FR-65…70 con evidencia o «manual pendiente», deuda residual y checklist manual del usuario en Windows real (R48: Ctrl+clic con Claude Code y tmux `mouse on`, sin informes de ratón y sin modo colgado; R49: ruta partida y cajas de TUI; R54: OSC 8 en tmux ≥ 3.4; R55: subrayado sin foco; apertura en proyecto WSL y Windows, imagen, carpeta, URL, fuera de proyecto, archivo borrado; Ctrl+clic fuera del menú contextual; modo copia y scrollback; helper antiguo).
- Actualizar `PROJECT-STATE.md` y deuda residual en `docs/stories/README.md`.
**No incluye:** funcionalidad nueva (los defectos encontrados vuelven como story).

**Riesgos técnicos que Dev y QA deben cubrir**
1. Medir con base/nuevo alternados; frío real solo si el usuario lo permite.
2. NFR-7 sensible al estado del host (E1): medir en reposo y registrar la carga de fondo; **Windows real**.
3. Wakeups en reposo y coste con salida continua (S190): medir con y sin Ctrl.
4. Limpieza de residuos de Windows tras cada medición (CLAUDE.md).

**Criterios de aceptación**
- Given los benchmarks, Then NFR-1 < 300 ms, NFR-2 < 10 ms, NFR-6 < 1 %, NFR-7 < 2 s y NFR-4 < 150 MB con 10 terminales (o «Marginal»), sin empeorar > 10 % ni > 10 MB frente a v1.4 (FR-70).
- Given NFR-7 con el host en reposo, Then el resultado queda < 2 s o se documenta como «Marginal» con la causa y la carga del host (E1 de la 79).
- Given idle con y sin terminales, Then 0 wakeups extra y CPU < 1 % (FR-70 AC1).
- Given `cat` grande sin Ctrl, Then el coste es idéntico a v1.4 dentro del ruido (FR-70 AC2).
- Given Ctrl+mover sobre una fila de 500 columnas, Then la detección tarda < 1 ms sin contar el FS (FR-70 AC3) y hay como máximo 1 comprobación de existencia en vuelo por panel (FR-70 AC4).
- Given el manual y `agm-core::shortcuts`, Then el manual documenta el gesto y sus límites y el test de sincronía pasa.
- Given `docs/v1-5-resultados.md`, Then cada AC de FR-65…70 aparece con evidencia o «manual pendiente» y contiene el checklist manual del usuario (FR-70 AC5).
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y los pares de contraste de `agm-theme` (NFR-8). NUNCA `cargo fmt`.
- Given que termina cada prueba/compilación en Windows, Then se borran la copia de `scripts/sync-win.sh`, sus `target\`, ejecutables, capturas/logs/JSON sueltos, `%TEMP%\agm-*` y los archivos de prueba (CLAUDE.md); tras fusionar se borra el `target/` del worktree WSL.
**Pruebas:** mediciones NFR en Windows real; unitarias solo si se añade algún atajo. QA FOCALIZADO ≤ 40 min (S84): diff + documentos + solo los criterios de riesgo no verificados por Dev; SIN repetir las mediciones (las hace esta story). QA valida contra PRD §2f y architecture §13, no solo que funcione.
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas.
**Notas de arquitectura:** §13.6, R48–R56.

## 🔗 Relacionado
[[79-cierre-v1-4-nfr]] · [[80-enlaces-detector-y-apertura]] · [[81-enlaces-stat-cwd-helper]] · [[82-enlaces-gesto-terminal]] · `docs/prd.md` §2f · `docs/architecture.md` §13
