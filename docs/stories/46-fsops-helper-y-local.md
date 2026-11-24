# 46 — Operaciones de archivo: helper y Windows local, sin UI (S68, S72, S73)
**Objetivo:** el núcleo de FR-35: copiar, mover, borrar, renombrar, crear archivo/carpeta de forma segura en WSL (helper) y Windows, sin tocar la interfaz.
**Cubre:** FR-35 (núcleo), NFR-6; S68, S72, S73; R17.
**Dependencias:** ninguna. Paralelo con 45.
**Alcance — incluye:**
- Feature `fsops` en `HelloOk` (sin subir `PROTO_VERSION`=1); tramas `0x0E FsOp{op: copy|move|delete|mkdir|touch|rename, src[], dst, conflict, root, allow_src[]}`, `0x8E FsResult{done, progress{n,total,bytes}, items[], error}` (progreso ≤ 5/s) y `0x0F FsCancel{id}`; helper sin la feature ⇒ el cliente informa «reinstala el helper».
- `agm-helper/src/fsops.rs` (junto a `write.rs`) y `agm-core::fsops` (Windows local, mismo contrato y tests): hilo por petición, cancelable, nunca en el hilo de UI.
- Confinamiento: rutas absolutas sin `..`/NUL; destino canonicalizado bajo `root`; origen por `symlink_metadata` (enlaces como enlaces); rechazos de raíz, origen == destino y destino dentro del origen. Orígenes fuera de `root` solo para copiar y solo bajo `/mnt/<unidad>/` o `allow_src`.
- Conflicto: «nombre copia», «copia 2»…; mover sobre existente con `conflict=replace`. Windows: validar nombres (`<>:"/\|?*`, `CON`/`NUL`, punto/espacio final, ≤ 255), borrar = papelera (`SHFileOperationW` con `FOF_ALLOWUNDO`); WSL: borrado definitivo.
**No incluye:** cualquier UI, atajos, menú contextual, portapapeles de Windows y drag & drop (47–49), cola FIFO de la UI.

**Riesgos técnicos que Dev y QA deben cubrir**
1. Escrituras fuera del proyecto, con `..` o enlaces que apuntan fuera (R17): tests hostiles y árbol de ataque (como stories 14/26).
2. Nada por `wsl.exe` ni cadena de shell: campos JSON a un helper vivo; consultas auxiliares con argv separados.
3. Mover entre FS = copia verificada y luego borrado; cancelar deja lo copiado e informa; copias de enlaces circulares sin bucle.
4. Compatibilidad: helper nuevo con cliente viejo y viceversa; el vigilante absorbe las escrituras sin bucles (sin eventos propios).
5. Nombres con espacios, comillas, `$()`, `;`, ñ, inválidos en Windows.

**Criterios de aceptación**
- Given las operaciones sobre un proyecto WSL y uno Windows, Then copiar/mover/borrar/renombrar/crear dan contenido idéntico (hash) y respetan los conflictos S72.
- Given `..`, enlaces hacia fuera, raíz como origen o destino dentro del origen, Then se rechazan sin modificar nada.
- Given una copia grande, Then emite progreso ≤ 5/s y se cancela en < 1 s dejando lo ya copiado informado.
- Given un helper sin `fsops`, Then el cliente lo detecta y no envía tramas desconocidas.
- Given `bench/startup.ps1`, `--bench latency` (n ≥ 200) e `idle.ps1` (6 `claude`, 5 min, n = 3), Then NFR-1 < 300 ms, NFR-2 app p50 < 10 ms (holgura ≥ 1 ms) y NFR-6 < 1 %, sin empeorar más de 5 ms, 1 ms y 0,1 puntos respecto a master (cifras antes/después citadas; binarios base/nuevo alternados, ventana activa).
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y los pares de contraste de `agm-theme` (NFR-8) si se añaden tokens.
- Given que termina cada prueba/compilación en Windows, Then se borran la copia de `scripts/sync-win.sh` (`C:\Users\angel\dev\<tuya>` con su `target\`), ejecutables copiados, capturas/logs/JSON sueltos en `C:\Users\angel\dev\` y `%TEMP%\agm-*`; lo que deba conservarse se trae antes a `docs/qa`/`bench/results`; tras fusionar se borra el `target/` del worktree WSL (CLAUDE.md, regla del usuario 2026-11-23). Una sola copia de compilación de Windows viva por subagente.
**Cómo verificar:** `scripts/check.sh`; `tests/wsl_hostile.rs` ampliado; tests de confinamiento en ambos lados; QA con árbol de ataque. QA valida contra FR-35 y §9.7.
**Notas de arquitectura:** §9.7; R17.

## 🔗 Relacionado
[[45-externas-operables-sin-obsoletas]] · [[47-arbol-operaciones-ui]] · `docs/prd.md` FR-35, S72, S73
