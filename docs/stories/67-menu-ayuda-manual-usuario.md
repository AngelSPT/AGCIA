# 67 — Menú «Ayuda» y manual de usuario
**Objetivo:** Dropdown «Ayuda» junto a «Archivo» con la opción «Manual de usuario», que abre dentro de AGCIA un manual completo con guía de atajos, sincronizada por test con el registro de atajos.
**Cubre:** FR-49.
**Dependencias:** 51–65 y 68 (el manual documenta todas sus funciones y atajos; el contenido definitivo se redacta tras la 65). El menú y la vista pueden implementarse antes con un manual provisional, pero la story no se cierra hasta que el contenido esté completo.
**Paralelizable con:** —. (Última antes del cierre; toca `tabs.rs`, no fusionar a la vez que otra story de esa zona.)
**Archivos a tocar:** `docs/manual-usuario.md`, `crates/agm-core/src/{shortcuts,file_menu}.rs`, `crates/agm-ui/src/{tabs,window_frame,code_view}.rs`, `crates/agm-ui/src/manual_view.rs` (nuevo), `crates/agm-ui/src/palette.rs`
**Alcance — incluye:**
- Registro único `agm-core::shortcuts` (id, tecla, ámbito, descripción) consultado por el manejador de teclado y la paleta (migración incremental, architecture §10.5c).
- Menú de barra genérico (`MenuId::{File, Help}`), «Ayuda» a la derecha de «Archivo», fila «Manual de usuario»; `Alt+H` (solo fuera del terminal, S127) y `F1`.
- Vista `MainView::Manual` de solo lectura con resaltado md y wrap, Esc/cerrar vuelve con foco restaurado, reabrir no duplica.
- `docs/manual-usuario.md` embebido con `include_str!`: qué es AGCIA, proyectos/pestañas, terminales y paneles, shell vs claude, recuperar terminal, árbol y operaciones, portapapeles/arrastre, visor/editor, Panel de sesiones y permisos, panel de uso de IA, decoración git, persistencia/reenganche, solución de problemas y guía de atajos con explicación de cada uno.
- Tests: sincronía registro↔manual y encabezados esperados.
**No incluye:** «Acerca de», actualizaciones, enlaces web, tabla de contenidos interactiva, traducción a otros idiomas.

**Riesgos técnicos que Dev y QA deben cubrir**
1. `Alt+H` no debe romper readline en el terminal; `F1` no debe romper el TUI de `claude`.
2. Hit-test de la barra de título (story 38) y menú «Archivo» sin regresión con el segundo menú.
3. Manual desactualizado: el test de sincronía debe fallar si se añade un atajo sin documentar.
4. `include_str!` con ruta fuera del crate: comprobar compilación en Windows (`sync-win.sh`).

**Criterios de aceptación**
- Given la barra de título, Then «Ayuda» aparece junto a «Archivo», abre con clic, `Alt+H` (fuera del terminal) y `F1`, navega con flechas y cierra con Esc/clic fuera; solo un menú abierto a la vez.
- Given «Manual de usuario», Then abre la vista de solo lectura con resaltado md y ajuste de línea; no se puede editar; Esc vuelve con foco restaurado; reabrir enfoca la misma vista; sin red ni carpeta abierta.
- Given el registro de atajos, Then el test comprueba que cada atajo y su explicación aparecen en la guía del manual, y que la guía no lista atajos inexistentes.
- Given el manual, Then contiene todas las secciones del alcance (test de encabezados) y el usuario lo revisa en el checklist de la story 66.
- Given la zona de arrastre y botones de ventana, y el menú «Archivo», Then no regresionan.
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y los pares de contraste de `agm-theme` (NFR-8) si se añaden tokens.
- Given que termina cada prueba/compilación en Windows, Then se borran la copia de `scripts/sync-win.sh`, sus `target\`, ejecutables, capturas/logs sueltos y `%TEMP%\agm-*` (CLAUDE.md); tras fusionar se borra el `target/` del worktree WSL.
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas. QA FOCALIZADO (S84): diff + tests de los crates tocados + solo los criterios de riesgo no verificados por Dev; SIN mediciones NFR ni repetir el e2e del Dev (las mide la story 66). QA valida contra el PRD §2c y architecture §10, no solo que funcione.
**Notas de arquitectura:** §10.5c (S111–S113), S81 (Alt+F).

## 🔗 Relacionado
[[44-menu-archivo-favoritos]] · [[66-cierre-v1-2-nfr]] · `docs/prd.md` §2c (FR-49) · `docs/architecture.md` §10.5c

## Añadido por el orquestador (QA 58 S3)
- Registrar en `agm-core::shortcuts` y documentar en el manual ambos atajos del ajuste de línea (Alt+Z y Alt+Mayús+Z, con nota de que el overlay de NVIDIA puede capturar Alt+Z) y añadir un comando «Ajuste de línea» a la paleta.
- (Orquestador, FR-50) El manual documenta también la recarga de archivos cambiados en disco (story 68): recarga automática sin cambios, banda «Recargar / Mantener los míos», aviso de borrado.
