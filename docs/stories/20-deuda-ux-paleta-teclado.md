# 20 — Deuda UX (2/2): paleta, fuzzy con acentos y teclas muertas
**Objetivo:** que visor y paleta manejen bien el teclado en español y que Ctrl+P no pise readline.
**Cubre:** FR-25 (c); criterio PRD v1 (5); S38.
**Dependencias:** 19 (InputGate). Hito v1-01.
**Alcance — incluye:**
- Paleta a `Ctrl+Shift+P`; `Ctrl+P` solo con el foco en árbol/visor (en el terminal vuelve a readline).
- Paleta y visor con `EntityInputHandler` propio: consumen IME/teclas muertas/AltGr sin reenviar nada a tmux.
- Fuzzy con clave normalizada (NFD sin marcas, minúsculas) precalculada al listar; listado y fuzzy en tarea de fondo con cancelación por generación (sin bloquear el hilo de UI).
- Visor: scroll horizontal y teclado básico (flechas, AvPág, Inicio/Fin) si cabe sin rediseñar (el diseño visual va en la 25).
- `treeopen:` del arnés abre archivos de subcarpetas sin expandir (backlog 14).
- Casos en `tests/wsl_hostile.rs` si algún texto de la paleta llega a un comando tmux/wsl (no debería).
**No incluye:** rediseño visual de paleta/visor (25), edición (34).
**Criterios de aceptación**
- Given el foco en el terminal, When pulso Ctrl+P, Then readline recibe `^P` (historial) y la paleta no se abre; con Ctrl+Shift+P sí se abre.
- Given la paleta con archivos `canción.rs` y `cancion.rs`, When escribo `cancion`/`canción`, Then ambos aparecen.
- Given la paleta o el visor enfocados, When tecleo `´a`, `~n`, `^a`, `¨u` y AltGr `~ @ { }`, Then el texto aparece correcto en la paleta y NO llega a ningún panel tmux (comprobar con `capture-pane`).
- Given un repo de 20 k ficheros, When escribo en la paleta, Then la UI no se bloquea (frame < 16,7 ms) y una pulsación nueva cancela la búsqueda anterior.
**Cómo verificar:** tests unitarios de normalización/cancelación; `bench/ime-test.ps1` (con `AGM_STATE_DIR` de prueba); manual con teclado real en la paleta y el visor (pendiente del usuario).
**Notas de arquitectura:** §8.4 (paleta, fuzzy, EntityInputHandler), §5 (entrada de texto).
