# 148 — Registro de atajos de v1.9
**Objetivo:** Registrar de una vez TODOS los atajos nuevos de v1.9 en `agm-core::shortcuts` y en la guía del manual, y añadir la validación de chords dinámicos (tareas), para que ninguna otra story de v1.9 toque `shortcuts.rs`.
**Cubre:** FR-105/106/107/109/110 (S324) · architecture §18.
**Referencias:** docs/prd.md §2j; docs/architecture.md §18 (18.1 atajos); `crates/agm-core/src/shortcuts.rs` (`SHORTCUTS`, `Scope::mask`, `KeyMap::check_static`/`check_conflict`); `docs/manual-usuario.md` «Guía de atajos»; story 126 (modelo).
**Dependencias:** —. **Paralelizable con:** 149.
**Archivos a tocar:** `crates/agm-core/src/shortcuts.rs` (+ tests), `docs/manual-usuario.md` (solo la guía de atajos).
**No tocar:** Comportamiento de terminal/panel (lo cablean 152–168); `file_menu.rs`; el resto del manual (169).

**Supuestos**
- S324: ids `terminal.search_scrollback` `Ctrl+Shift+F` (`Scope::Terminal`; `outside.search_project` conserva `Ctrl+Shift+F` fuera del terminal: máscaras disjuntas), `global.session_history` `Ctrl+Shift+A`, `global.prompt_templates` `Ctrl+Shift+I`, `global.send_to_sessions` `Ctrl+Shift+Q` (`Scope::Global`). Tareas y plantillas de layout no tienen chord por defecto.
- Nueva API `shortcuts::check_dynamic(chord, taken) -> Result<(), Reject>`: aplica `check_static` con ámbito `Global`, rechaza chords del registro y los ya tomados por otra tarea; `Ctrl+Alt+<carácter>` se rechaza (AltGr): el `Ctrl+Alt+1` del PRD no es válido en teclado español.
- Los chords nuevos son reasignables (`REASSIGNABLE`) salvo `terminal.search_scrollback` si el test de la tabla lo exige; la banda de búsqueda usa Enter/Mayús+Enter/Esc internos (no F3: lo usan `mc`/`less`).

**Criterios de aceptación**
- Given el registro, Then cada id anterior existe con su ámbito y descripción y el test de colisiones por máscara pasa (sin solapes con `outside.search_project`, `terminal.paste_always`, `OPEN_FOLDER`, `CLAUDE_HERE`).
- Given `resolve("Ctrl+Shift+F", Scope::Terminal)` y `resolve("Ctrl+Shift+F", Scope::OutsideTerminal)`, Then devuelven `terminal.search_scrollback` y `outside.search_project` respectivamente (FR-109 AC4).
- Given `check_dynamic` con `Ctrl+Alt+1`, `Ctrl+Shift+D` (ya registrado) y `Ctrl+Shift+F5`, Then rechaza los dos primeros (`AltGr`, `Conflict`) y acepta el tercero.
- Given la guía del manual, Then lista cada entrada nueva (el test de sincronía registro↔manual pasa).

## 🔗 Relacionado
[[architecture]] §18 · `docs/prd.md` §2j
