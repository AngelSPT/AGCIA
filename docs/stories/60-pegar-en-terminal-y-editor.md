# 60 — Pegar imagen/texto/archivos en terminal y editor
**Objetivo:** Ctrl+V, Ctrl+Shift+V y «Pegar» del menú en terminal; editor avisa con imagen.
**Cubre:** FR-41 (b, c).
**Dependencias:** 52, 59.
**Paralelizable con:** 61 no (mismo term_view.rs); cadena X sí.
**Archivos a tocar:** `crates/agm-ui/src/{term_view,winclip,tabs}.rs`, `crates/agm-ui/src/code_view/editing.rs`, `crates/agm-core/src/pathfmt.rs`
**Alcance — incluye:**
- Terminal: imagen ⇒ PNG en `%TEMP%\agm-paste\` y ruta (a `/mnt/c/...` en WSL) con `pathfmt`, bracketed paste si DEC 2004, sin Intro; texto ⇒ `paste_text` (íntegro, 100 KB); `CF_HDROP` ⇒ rutas entrecomilladas.
- `Ctrl+V` envía `0x16` solo con portapapeles sin imagen, archivos ni texto.
- Menú contextual «Pegar» propio (con guard, sin menú de tmux, 52).
- Limpieza de `agm-paste` al cerrar y > 24 h al arrancar (hilo de fondo).
- Editor: texto pega; imagen no hace nada y avisa.
**No incluye:** arrastrar a terminal (61).

**Riesgos técnicos que Dev y QA deben cubrir**
1. Inyección por rutas hostiles.
2. El temporal bajo `/mnt/c` debe ser legible desde WSL (`test -f`) — Windows real.

**Criterios de aceptación**
- Given Ctrl+V con un recorte en un shell WSL, Then se inserta una ruta que existe (`test -f`) sin Intro; el PNG se borra al cerrar o a las 24 h.
- Given 100 KB con tildes y saltos de línea, Then llega íntegro (hash) a `cat > f`.
- Given rutas con espacios, comillas, `$` y no ASCII, Then no inyectan comandos.
- Given portapapeles vacío/no soportado, Then aviso discreto sin bloquear la entrada.
- Given el editor con imagen en el portapapeles, Then no hace nada y avisa.
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y los pares de contraste de `agm-theme` (NFR-8) si se añaden tokens.
- Given que termina cada prueba/compilación en Windows, Then se borran la copia de `scripts/sync-win.sh`, sus `target\`, ejecutables, capturas/logs sueltos y `%TEMP%\agm-*` (CLAUDE.md); tras fusionar se borra el `target/` del worktree WSL.
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas. QA FOCALIZADO (S84): diff + tests de los crates tocados + solo los criterios de riesgo no verificados por Dev; SIN mediciones NFR ni repetir el e2e del Dev (las mide la story 66). QA valida contra el PRD §2c y architecture §10, no solo que funcione.
**Notas de arquitectura:** §10.5 (S88, S104).

## 🔗 Relacionado
[[59-pegar-imagen-nucleo-y-arbol]] · `docs/prd.md` §2c · `docs/architecture.md` §10

## Añadido por el orquestador (QA 56 D2/O1, docs/qa/56.md)
- D2: `TERM_MIN = 320` incluye la columna de la lista de terminales (176 px), así que el panel puede quedar en ~144 px y ninguna cabecera cabe. Hacer que el mínimo cuente el área de paneles (o plegar la lista bajo cierto ancho). Criterio: con el visor al máximo, la cabecera del panel muestra sus botones.
- O1: tras Ctrl+Shift+D/E con el foco en visor o árbol, el foco de teclado debe ir al terminal nuevo.
