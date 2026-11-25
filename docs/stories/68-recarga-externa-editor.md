# 68 — Recarga de archivos abiertos cambiados en disco
**Objetivo:** El visor/editor recarga un archivo abierto cuando otro programa lo cambia en disco, sin pisar cambios sin guardar y sin sondeo, reutilizando los eventos de FS del árbol.
**Cubre:** FR-50.
**Dependencias:** 55 (modo edición directa y cabecera), 58 (wrap; posición por línea), 62 (decoración git; evento por `on_paths`/`on_fs`), todas ya fusionadas.
**Paralelizable con:** cadena Y (no toca `term_view.rs` ni `winclip.rs`). No con otra story que toque `code_view.rs`/`editing.rs`.
**Archivos a tocar:** `crates/agm-core/src/{tree,filewatch}.rs` (nuevo `FileWatchHub`), `crates/agm-ui/src/{tree_view,tabs}.rs` (solo el reenvío de `TreeEvent::FileChanged`), `crates/agm-ui/src/code_view.rs`, `crates/agm-ui/src/code_view/{editing,extwatch}.rs` (nuevo), `crates/agm-theme/src/*` (solo si falta algún token para la banda)
**Alcance — incluye:**
- `FileWatchHub` en `agm-core`: conjunto de rutas abiertas por pestaña, receptor de `on_paths` (architecture §10.5d); emite `TreeEvent::FileChanged(Vec<String>)` solo si el evento toca un visor abierto o su carpeta padre. Sin watches ni temporizadores nuevos.
- `CodeView`: debounce ~150 ms, `stat` + comparación con `DiskStamp {mtime, size, sha256}` en hilo de fondo, generación `reload_gen` contra lecturas obsoletas; comprobación única al enfocar para archivos sin cobertura de watch (S135).
- Política: `dirty == false` ⇒ `reload_in_place` (cursor por línea/columna acotada, scroll por línea superior, selección descartada si inválida, historial de deshacer reiniciado); `dirty == true` ⇒ banda no modal «El archivo cambió en disco» con «Recargar (descartar mis cambios)» y «Mantener los míos»; borrado/renombrado externo ⇒ «borrado en disco», búfer conservado, Guardar recrea (`create = true`).
- Eco del guardado ignorado por sello mtime+tamaño+hash del último guardado; guardado tras «Mantener» protegido con `expect_sha256` y confirmación de sobrescritura.
- Archivos > 2 MiB en solo lectura también se recargan.
- Tests: eco, ráfagas, rename atómico, carrera «editar mientras llega la lectura», recarga con y sin cambios, borrado y recreación.
**No incluye:** merge de tres vías, vista diff previa, seguir renombrados externos, recarga del manual (FR-49), watch de carpetas ignoradas.

**Riesgos técnicos que Dev y QA deben cubrir**
1. Pérdida de datos: la comprobación de `dirty` debe hacerse en el hilo de UI al aplicar la recarga, no al leer (R33).
2. Falsos positivos por eco del guardado, escritura atómica de otros programas y antivirus (R32); probar en Windows real y WSL.
3. Cobertura del watch: archivos en carpetas ignoradas, fuera de raíz y modo degradado (R34).
4. Ráfagas (p. ej. 100 escrituras) sin bloquear la UI ni relecturas en cascada.
5. Posición de cursor/scroll con wrap activo (FR-43) y archivos que se acortan.

**Criterios de aceptación**
- Given un archivo abierto y limpio, When otro proceso lo reescribe, Then el visor muestra el contenido nuevo en < 1 s (Windows y WSL) con cursor y scroll en la misma línea (o la última si se acortó) y sin perder el foco.
- Given cambios sin guardar, When el archivo cambia en disco, Then el búfer no se altera y aparece la banda con ambas acciones; «Recargar» carga el disco y descarta lo propio; «Mantener» oculta la banda hasta un cambio posterior; guardar tras «Mantener» avisa de la sobrescritura.
- Given que el usuario guarda desde AGCIA (incluso con ráfaga de eventos), Then no hay recarga ni banda.
- Given que el archivo se borra o renombra fuera, Then aparece «borrado en disco», el texto se conserva y Guardar lo recrea; si reaparece dentro del debounce (escritura atómica) se trata como modificación.
- Given un archivo > 2 MiB en solo lectura, Then se recarga igual; si pasa a binario o supera el límite, Then el visor muestra el estado correspondiente sin romperse.
- Given 100 escrituras seguidas, Then hay 1-2 relecturas a lo sumo y la interfaz no se bloquea.
- Given visores inactivos, Then 0 wakeups, 0 temporizadores, 0 procesos y 0 watches nuevos.
- Given la banda, Then usa solo tokens de `agm-theme` (`no_literals`, contraste ≥ 4,5:1) y no regresiona FR-38, FR-43, FR-48 ni deshacer/rehacer.
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y los pares de contraste (NFR-8) si se añaden tokens.
- Given que termina cada prueba/compilación en Windows, Then se borran la copia de `scripts/sync-win.sh`, sus `target\`, ejecutables, capturas/logs sueltos y `%TEMP%\agm-*` (CLAUDE.md); tras fusionar se borra el `target/` del worktree WSL.
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas. QA FOCALIZADO (S84): diff + tests de los crates tocados + solo los criterios de riesgo no verificados por Dev; SIN mediciones NFR ni repetir el e2e del Dev (las mide la story 66). QA valida contra el PRD §2c (FR-50, S135–S140) y architecture §10.5d, no solo que funcione.
**Notas de arquitectura:** §10.5d (S114–S117), R32–R34, S25/FR-25 (`expect_sha256`).

## 🔗 Relacionado
[[55-editor-siempre-edicion-e-ibeam]] · [[58-soft-wrap-editor]] · [[62-decoracion-git-arbol-y-visor]] · [[67-menu-ayuda-manual-usuario]] · [[66-cierre-v1-2-nfr]] · `docs/prd.md` §2c (FR-50) · `docs/architecture.md` §10.5d
