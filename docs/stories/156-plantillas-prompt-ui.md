# 156 — Plantillas de prompt: Ajustes, paleta y selector
**Objetivo:** Editor de plantillas en Ajustes, comandos `plantilla: …` en la paleta, `Ctrl+Shift+I` (selector) e «Insertar» en el terminal activo sin Intro.
**Cubre:** FR-106 (S332) · architecture §18.
**Referencias:** docs/architecture.md §18.2; `agm-ui/src/{settings_view/,palette.rs,tabs/menus.rs,term_view/paste.rs (paste_text)}`; `file_menu::Cmd` (variantes con índice `Cmd::Prompt(u16)`); stories 148, 155.
**Dependencias:** 148, 155. **Paralelizable con:** 166.
**Archivos a tocar:** `crates/agm-ui/src/{settings_view/*,palette.rs,tabs/menus.rs,tabs/links_palette.rs}`, `crates/agm-core/src/file_menu.rs`.
**No tocar:** `shortcuts.rs`; `library.rs` (155); `code_view*`.

**Supuestos**
- «Insertar» usa `paste_text` (bracketed si la app lo activó); texto multilínea sin bracketed pasa por la confirmación de FR-112 si la 158 ya está fusionada; nunca envía Intro (S239).
- `{seleccion}` = selección del editor o, si no hay, la del terminal activo; sin ninguna, se pide el valor.

**Criterios de aceptación**
- Given una plantilla con `{archivo}` y un archivo abierto en el editor, Then «Insertar» escribe su ruta en el terminal activo sin Intro (AC2, AC4).
- Given un texto multilínea, Then se pega con bracketed paste (AC3).
- Given la paleta y `Ctrl+Shift+I`, Then listan las plantillas del proyecto y las globales; sin terminal activo el comando queda deshabilitado.
- Given Ajustes, Then se puede crear, editar y borrar; el duplicado muestra el motivo (AC1, AC5).
- `scripts/check.sh` verde; tests puros sin gpui donde aplique. QA focalizado (funcional + tests): **sin mediciones de rendimiento** (solo la 170, S340).

## 🔗 Relacionado
[[architecture]] §18 · `docs/prd.md` §2j

> Nota del orquestador (QA 155): `library::expand` NO sanea los valores sustituidos: `{seleccion}`/`{archivo}` pueden traer `\n`, ESC o `ESC[201~`. Antes de enviar el texto como teclas a una sesión, sanear (quitar ESC/C0 salvo `\n`/`\t`, neutralizar secuencias de bracketed paste) y acotar tamaño; respetar S329 (sin Intro final) y S336 (confirmar pegado multilínea). `add_prompt`/`add_layout` pueden devolver `LibError::Full` (topes 500/200): mostrar aviso.
