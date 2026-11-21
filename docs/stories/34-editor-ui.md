# 34 — Edición ligera en el visor (UI)
**Objetivo:** editar y guardar archivos desde el visor con resaltado, sin convertirse en IDE.
**Cubre:** FR-17 (UI), criterio PRD v1 (4), NFR-8/9.
**Dependencias:** 33, 25, 20 (IME en visor). Hito v1-08.
**Alcance — incluye:**
- El visor sigue siendo solo lectura por defecto; modo edición explícito (acción/atajo), con cursor, selección, inserción/borrado, deshacer/rehacer, Ctrl+S, indicador de modificado y aviso de salir sin guardar.
- `EntityInputHandler` en el editor (teclas muertas, AltGr, IME) sin fuga a tmux.
- Resaltado incremental con checkpoints de `ParseState` cada 64 líneas.
- Diálogos de conflicto (sobrescribir/recargar), de finales mezclados y de codificación Windows-1252 con tokens; estado «limpio» solo tras `WriteOk`.
- Sin refactor, LSP ni depurador.
**No incluye:** búsqueda/reemplazo avanzado, multi-cursor.
**Criterios de aceptación**
- Given un archivo CRLF Windows-1252, When edito una línea y guardo, Then solo cambian esos bytes y se conservan codificación y EOL.
- Given un conflicto externo, When guardo, Then la UI ofrece sobrescribir/recargar y no marca limpio.
- Given tecleo `´a`, `~n`, AltGr `{}` en el editor, Then el texto es correcto y no llega a ningún panel.
- Given un archivo de 1 MB, Then edición fluida (frame < 16,7 ms al teclear) y apertura < 100 ms.
- Given cerrar con cambios sin guardar, Then pide confirmación.
**Cómo verificar:** pruebas manuales con teclado real; arnés con `test-hooks`; capturas; comparación de hashes tras guardar.
**Notas de arquitectura:** §8.3, §8.4 (EntityInputHandler).

**Observaciones de QA 33 (docs/qa/33.md) a resolver aquí:**
- O1 (media): `ropey` con features por defecto cuenta VT/FF/NEL/LS/PS como salto de línea (`len_lines()` 6 donde se esperan 2; `line(i)` solo recorta `\n`). Usar `ropey` con `default-features=false` (sin `unicode_lines`) o numerar líneas solo por `\n`.
- O7: `new_file` guarda sin salto final salvo `set_final_newline(true)`: decidir el valor por defecto en la UI.
- O8: tras timeout/caída del helper a mitad de guardado el documento sigue sucio y el siguiente guardado da `conflict`: la UI debe ofrecer sobrescribir (`SaveOpts::overwrite`) o recargar.
- Menores (helper/core): O3 creación de fichero nuevo por `hard_link` sin fallback a rename (FS sin enlaces duros); O4 fichero escribible por grupo de otro propietario da `perm`; O5 `disk_sha` detecta «no existe» por texto del error (usar `code`); O6 temporales `.nombre.agm-*.tmp` huérfanos tras caída real, sin barrido.
