# Story 77 — notas Dev para QA (lotes: motor y planes)

## Qué cambia
- `agm-proto`: `FsOpReq.keep_going` (`serde(default)`, no se serializa si es `false`), `FsResult.failures: Vec<FsFailure{src,code,message}>` (omitido si vacío). `PROTO_VERSION` sigue en 1.
- `agm-fsops` (fase 2): con `keep_going`, copiar/mover/borrar anotan el fallo del elemento y siguen. Siguen deteniendo: cancelación, conflictos y validación de fase 1. Un copiado cancelado a medias consta en `items` (como antes) y además en `failures` con código `cancelled` (para que «K de N» no lo cuente). Papelera de Windows (`trash_batch`): una sola llamada; solo si falla el lote Y hay `keep_going` reintenta elemento a elemento (los que ya no existen se dan por enviados).
- `agm-core::treeops`:
  - `Step.after_copy` (nuevo campo; `Step::new(root, req)` lo deja a `false`). Es el borrado del origen al cortar entre proyectos: su `req.src` se corresponde en orden con el de la copia anterior y `run_job` solo borra lo que la copia COPIÓ bien (`copied_flags`; ante la duda no borra).
  - `plan_paste` agrupa por (raíz del paso, op, dst, allow_src[, raíz de origen al cortar]) en un `FsOpReq` con N orígenes; cortar entre proyectos = `Copy` + `Delete{after_copy}` por origen, intercalados. Ignora hijos de otro elemento del portapapeles.
  - `plan_drop_many`, `plan_delete_many`, `delete_prompt_many`, `norecycle_prompt_many` (extra). `plan_drop`/`plan_delete` son el caso de 1 (misma firma).
  - `keep_going` solo se pone con más de 1 elemento: con 1 todo es idéntico a antes.
  - `run_job` rellena `JobResult.{failures,total,completed,summary,log_extra}`. Con fallos parciales (helper nuevo) `error = Some(code "partial", message = informe)`: así el llamador actual (agm-ui, que solo mira `error`) muestra el informe y no da el lote por bueno; `failures[].src` = ruta completa de lo fallido (UI 78: `rel_of` para seleccionar). Con helper antiguo (para en el primero): `summary` «K de N completados; se detuvo: …». Cancelar: `summary` «Cancelado: K de N completados; …» y el error sigue siendo `cancelled`.
  - `keep_origin`/D1 de QA 48: ahora se salta solo el borrado de la copia que omitió enlaces (antes se abandonaba el resto del trabajo); `kept_origin` sigue marcándose.
- `agm-ui` NO se toca (compila sin cambios: no construye `Step`/`FsOpReq`).

## Cómo probar
- WSL: `cargo test -p agm-core --lib treeops` (tests `s77_*`), `cargo test -p agm-fsops --test batch77`, `cargo test -p agm-helper --test fsops s77_` (helper real, `CARGO_BIN_EXE`), `cargo test -p agm-proto`.
- Windows (copia propia, ya limpiada): `cargo test -p agm-fsops` incluye `windows_papelera_por_lote_y_un_bloqueado_se_atribuye` (archivos `agm-d77-*` en `%TEMP%\agm-d77-trash-*`; los enviados a la papelera quedan en la Papelera del usuario con ese nombre).
- Los tests de «bloqueado» usan permisos Unix (carpeta 0555) y se saltan si corre como root; en Windows, archivo abierto con `share_mode(0)`.

## Riesgos para QA (no verificados del todo)
1. Emparejado `after_copy` por ruta/nombre cuando la copia terminó con fallos (`copied_flags`): probado en WSL→WSL con un origen ilegible; no probado WSL↔Windows real con enlaces de carpeta padre simbólicos.
2. `error = partial` en vez de `ok` con fallos parciales: la UI actual no emite `Moved`/`Deleted` para los completados de un lote parcial (la 78 debe hacerlo a partir de `failures`).
3. Cancelación a mitad de un `Move` entre volúmenes con varios elementos: el parcial se marca en `failures` (code `cancelled`), `JobResult.failures` lo filtra.
