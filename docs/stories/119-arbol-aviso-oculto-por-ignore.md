# 119 — Árbol: avisar cuando lo pegado/creado queda oculto por una regla de ignore
**Objetivo:** Si una operación del árbol (pegar imagen, pegar archivos, soltar desde fuera, nuevo archivo/carpeta, renombrar, duplicar) crea algo que el árbol no mostrará porque lo ignora `.gitignore` o `.git/info/exclude`, el usuario lo sabe al momento: aviso en el pie del árbol con el nombre, la regla y el archivo que la contiene. Hoy se guarda bien pero «desaparece» en silencio (solo se registra `arbol-ops: lo nuevo no llegó al listado en 3 s`).
**Origen:** incidencia del usuario 2026-11-30 en GMSPWEB: pegar una imagen «fallaba»; en realidad se guardaron 23 `captura-*.png` en la raíz, ocultas por la línea `captura-*.png` de su `.git/info/exclude` (local, no versionada). En los demás proyectos no existe esa regla.
**Cubre:** FR-33/FR-41 a (ajuste de UX); prepara FR-89 (113/114, mostrar ignorados), que es la solución de fondo.
**Referencias:** `crates/agm-ui/src/tree_view/ops.rs` (`paste_image`, `select_when_listed`, `apply_pending`, `PENDING_MAX`), `crates/agm-tree/src/lib.rs` (`Filter`, reglas `.gitignore` + `.git/info/exclude`).
**Dependencias:** se basa en la rama de la 118 (mismo módulo). **Paralelizable con:** QA 118.
**Archivos a tocar:** `crates/agm-tree/src/lib.rs` (API nueva `Filter::why_ignored(path, is_dir) -> Option<IgnoreReason { pattern, source }>` usando `Gitignore::matched_path_or_any_parents` → `Match::Ignore(glob)`: `glob.original()` y `glob.from()`), `crates/agm-ui/src/tree_view/ops.rs` (+ `tree_view.rs` si hace falta), `docs/manual-usuario.md` (una línea).
**No tocar:** `agm-proto`, helper (sin cambio de protocolo), `term_view`.

**Supuestos**
- S294: la comprobación se hace solo cuando lo esperado no aparece en el listado (`apply_pending` con timeout) o, mejor, nada más terminar la operación con éxito; en segundo plano, construyendo un `Filter` sobre la raíz del proyecto (ruta Windows o UNC `\\wsl.localhost\...`; lectura puntual de unos pocos `.gitignore`, sin recorrer el árbol). Sin coste en reposo.
- S295: texto (NFR-9, centralizado como el resto): «Guardado «captura-…png», pero no se muestra: lo oculta la regla `captura-*.png` de .git/info/exclude». Sin regla identificable (otra causa): no se muestra aviso nuevo (comportamiento actual).
- S296: no se modifica nunca el `.gitignore`/`exclude` del usuario desde AGCIA en esta story.

**Criterios de aceptación**
- Given un proyecto con `captura-*.png` en `.git/info/exclude`, When pego una imagen en el árbol, Then aparece el aviso con la regla y el origen `.git/info/exclude` y no se queda «Guardando imagen…».
- Given `*.log` en `.gitignore` de una subcarpeta, When creo `a.log` en ella, Then aviso con origen `<sub>/.gitignore`.
- Given carpeta `dist/` ignorada, When pego un archivo dentro de una carpeta ignorada por un ancestro, Then aviso con la regla del ancestro.
- Given un proyecto sin reglas que afecten, Then sin aviso y se selecciona lo nuevo como hoy (sin regresión).
- Funciona con proyecto Windows y proyecto WSL (UNC).
- Tests unitarios de `why_ignored` (exclude, .gitignore anidado, negación `!`, ancestro ignorado). `scripts/check.sh` verde.
