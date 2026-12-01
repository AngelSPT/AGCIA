# 126 — Registro de atajos de v1.8
**Objetivo:** Registrar de una vez TODOS los atajos nuevos del editor en `agm-core::shortcuts` y en la guía del manual, resolviendo los choques con atajos existentes, para que ninguna otra story de v1.8 toque `shortcuts.rs`.
**Cubre:** FR-95…101 (S236, S306, S307) · architecture §17.
**Referencias:** docs/prd.md §2i; docs/architecture.md §17; `crates/agm-core/src/shortcuts.rs` (`SHORTCUTS`, `RESERVED`, `Scope::mask`); `docs/manual-usuario.md` «Guía de atajos».
**Dependencias:** —. **Paralelizable con:** 127.
**Archivos a tocar:** `crates/agm-core/src/shortcuts.rs` (+ tests), `docs/manual-usuario.md` (solo la guía de atajos).
**No tocar:** Comportamiento del editor (lo cablean 130–146); `file_menu.rs`.

**Supuestos**
- S306: Reabrir cerrado = `Alt+Shift+T`; seleccionar todas las coincidencias = `Alt+Shift+L` (`Ctrl+Shift+T`/`Ctrl+Shift+L` están en `OPEN_FOLDER`/`CLAUDE_HERE`). `Ctrl+Shift+F` sale de `RESERVED`.
- Ids propuestos: `editor.find` Ctrl+F, `editor.replace` Ctrl+H, `editor.goto` Ctrl+G, `editor.find_next` F3, `editor.find_prev` Shift+F3, `outside.search_project` Ctrl+Shift+F (OutsideTerminal), `editor.close_file` Ctrl+W, `editor.reopen_closed` Alt+Shift+T, `editor.nav_back/forward` Alt+←/→, `editor.diff_next/prev` Alt+F5 / Alt+Shift+F5, `editor.md_preview` Ctrl+Shift+V (Editor), `editor.comment` Ctrl+/, `editor.dup_up/down` Alt+Shift+↑/↓, `editor.move_up/down` Alt+↑/↓, `editor.select_next` Ctrl+D, `editor.select_all_matches` Alt+Shift+L, `editor.add_cursor` Ctrl+clic, `editor.column_select` Alt+Shift+clic, `editor.single_cursor` Esc (con multicursor).

**Criterios de aceptación**
- Given el registro, Then cada id anterior existe con su ámbito y descripción y el test de colisiones por máscara pasa (sin solapes con `OPEN_FOLDER`, `CLAUDE_HERE`, `terminal.paste_always`).
- Given la guía del manual, Then lista cada entrada nueva (el test de sincronía registro↔manual pasa).
- Given `Ctrl+Shift+F`, Then ya no figura en `RESERVED` y su test se actualiza.
- `scripts/check.sh` verde; tests puros sin gpui donde aplique. QA focalizado (funcional + tests): **sin mediciones de rendimiento** (diferidas al cierre de v1.9, S321).

## 🔗 Relacionado
[[architecture]] §17 · `docs/prd.md` §2i
