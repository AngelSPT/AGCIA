# 48 — Portapapeles de Windows y drop desde el Explorador (S69, S74, S78, S80)
**Objetivo:** que copiar/cortar/pegar del árbol se integre con el portapapeles de archivos de Windows y se pueda soltar desde el Explorador, incluidos WSL↔Windows y WSL↔WSL.
**Cubre:** FR-35 (AC 0), NFR-6; S69, S74, S78, S79, S80.
**Dependencias:** 47. (Puede fusionarse con 47 solo si cabe en una sesión corta; si no, queda separada.)
**Alcance — incluye:**
- Módulo `agm-ui::winclip` (crate `windows` con features `Win32_System_DataExchange`, `Win32_System_Memory`, `Win32_System_Ole`, `Win32_UI_Shell`): copiar/cortar publican `HDROP` (`DROPFILES{pFiles=20,fWide=1}`) y `Preferred DropEffect` (1 copiar, 2 mover); rutas WSL como `\\wsl.localhost\<distro>\…`; pegar lee ambos. `GetClipboardSequenceNumber` solo para atenuar filas «cortadas».
- Clasificación de rutas: `C:\…` ⇒ `/mnt/c/…`; UNC de nuestra distro ⇒ ruta Linux; otra distro u otro UNC ⇒ rechazo con mensaje. Cualquier combinación con WSL va por el helper (rutas `/mnt/<unidad>/…`); mover cruzado = copia y borrado del origen solo tras éxito completo.
- WSL→Windows: validar nombres con reglas de Windows antes de empezar y omitir enlaces con aviso.
- Drop desde el Explorador: `.on_drop::<ExternalPaths>` y `.drag_over` en filas/contenedor; destino = carpeta bajo el cursor, su padre o la raíz; COPIA (Mayús = mover solo si el vendor expone el efecto; si no, se documenta).
**No incluye:** arrastre del árbol hacia el Explorador (story 49 opcional; el camino garantizado es Copiar ⇒ Pegar en el Explorador), cambios en el vendor salvo necesidad justificada.

**Riesgos técnicos que Dev y QA deben cubrir**
1. Rutas hostiles y UNC de otra distro; HDROP mal formado o enorme no cuelga ni lee fuera de límites.
2. Cortar sin pegar no borra nada; el origen se borra solo tras copia verificada (S80).
3. Propiedad del portapapeles (`OpenClipboard` con reintentos acotados) sin bloquear el hilo de UI.
4. Hashes idénticos en Windows→WSL, WSL→Windows y WSL→WSL; origen intacto en copia.

**Criterios de aceptación**
- Given copiar un archivo y una carpeta en el Explorador y Ctrl+V en el árbol (proyecto Windows y proyecto WSL), Then se crean con hash idéntico; Ctrl+C en el árbol y pegar en el Explorador deja copias idénticas.
- Given pegar entre dos pestañas (Windows→WSL, WSL→Windows, WSL→WSL), Then hashes iguales y origen intacto; en cortar se borra solo tras copiar bien.
- Given soltar desde el Explorador, Then copia a la carpeta bajo el cursor (raíz si se suelta en vacío).
- Given `bench/startup.ps1`, `--bench latency` (n ≥ 200) e `idle.ps1` (6 `claude`, 5 min, n = 3), Then NFR-1 < 300 ms, NFR-2 app p50 < 10 ms (holgura ≥ 1 ms) y NFR-6 < 1 %, sin empeorar más de 5 ms, 1 ms y 0,1 puntos respecto a master (cifras antes/después citadas; binarios base/nuevo alternados, ventana activa).
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y los pares de contraste de `agm-theme` (NFR-8) si se añaden tokens.
- Given que termina cada prueba/compilación en Windows, Then se borran la copia de `scripts/sync-win.sh` (`C:\Users\angel\dev\<tuya>` con su `target\`), ejecutables copiados, capturas/logs/JSON sueltos en `C:\Users\angel\dev\` y `%TEMP%\agm-*`; lo que deba conservarse se trae antes a `docs/qa`/`bench/results`; tras fusionar se borra el `target/` del worktree WSL (CLAUDE.md, regla del usuario 2026-11-23). Una sola copia de compilación de Windows viva por subagente.
**Cómo verificar:** `scripts/check.sh`; pruebas reales con el Explorador y VS Code (capturas y hashes en `docs/qa/48/`). QA valida contra FR-35 y §9.7 (S69).
**Notas de arquitectura:** §9.7 (portapapeles, clasificación, DnD); S69 anula S74.

## 🔗 Relacionado
[[47-arbol-operaciones-ui]] · [[49-spike-arrastre-hacia-explorador]] · `docs/prd.md` FR-35, S69, S74, S79, S80
