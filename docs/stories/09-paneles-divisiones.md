# 09 — Paneles y divisiones por pestaña
**Objetivo:** dividir, cerrar, redimensionar y enfocar varios terminales (`claude`/bash) dentro de una pestaña.
**Cubre:** FR-7.
**Dependencias:** 08.
**Alcance — incluye:** árbol de divisiones en `agm-core`; atajos de teclado; foco; arrastre de separadores; cada panel = sesión `<proyecto>-<n>` y tipo (`claude`|`bash`); cierre de panel sin cuelgues de ConPTY. **No incluye:** persistencia del layout (10).
**Criterios de aceptación**
- Given una pestaña, When divido 3 veces y cierro 1 panel, Then el espacio se reparte y el foco pasa al vecino.
- Given 10 paneles abiertos, When mido `ram.ps1` (60 s), Then Private WS < 150 MB (marginal ≤ 250).
- Given redimensionar separadores, Then cada PTY recibe `resize` correcto (`stty size`).
**Cómo verificar:** `cargo.exe test -p agm-core layout::`; `bench/ram.ps1 -Terminals 10`; manual `stty size`.
**Notas de arquitectura:** architecture §2 (Terminales), §6 NFR-4.
