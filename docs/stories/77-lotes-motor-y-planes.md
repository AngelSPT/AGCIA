# 77 — Multiselección: motor y planes de lote
**Objetivo:** Preparar el núcleo (sin UI) para operar sobre N elementos con una sola operación: errores parciales (`keep_going`/`failures`), agrupación de pasos en un único `FsOpReq`, `plan_drop_many`, `plan_delete_many`, `after_copy` en el cortar entre proyectos y textos de confirmación.
**Cubre:** FR-59, FR-60, FR-62 (núcleo: errores parciales y cancelación), FR-63 (rutas por elemento); S170–S173, S181.
**Referencias:** architecture §12.3 (validación de destino), §12.4, R45; PRD §2e.
**Dependencias:** —
**Paralelizable con:** 76 (archivos distintos, ver abajo).
**Archivos a tocar (exclusivos de esta story):** `crates/agm-proto/src/lib.rs` (`FsOpReq.keep_going`, `FsResult.failures`, `FsFailure`), `crates/agm-fsops/*`, `crates/agm-helper/src/fsops.rs` y `crates/agm-helper/tests/fsops.rs` (papelera por lote con respaldo por elemento), `crates/agm-core/src/fsops.rs`, `crates/agm-core/src/treeops.rs` y `crates/agm-core/src/treeops/` (`plan_paste` agrupado, `plan_drop_many`, `plan_delete_many`, `delete_prompt_many`, `after_copy`, informe K de N de `run_job`).
**No tocar (son de la 76):** `crates/agm-ui/src/tree_view.rs`, `crates/agm-core/src/treesel.rs`, `crates/agm-core/src/tree.rs`, `crates/agm-core/src/shortcuts.rs`, `crates/agm-theme/*`.
**Conflictos previstos con la 78:** la 78 consume estas APIs y toca `agm-ui`; esta story no toca `agm-ui` (si algún llamador de `treeops` deja de compilar por un cambio de firma, mantener la firma antigua o adaptar el llamador con el cambio mínimo y mencionarlo en el informe).
**Alcance — incluye:**
- `agm-proto`: `FsOpReq.keep_going: bool` (`serde(default)`, defecto `false`); `FsResult.failures: Vec<FsFailure{src, code, message}>` (omitido si vacío). Sin subir `PROTO_VERSION`: un helper antiguo ignora el campo y se detiene en el primer error.
- `agm-fsops` fase 2: con `keep_going`, cada elemento falla por separado y sigue el resto; la cancelación y los conflictos de fase 1 siguen deteniendo; los completados no se revierten. Papelera por lote de Windows (`trash_win`): cae a elemento a elemento solo si falla el lote, para atribuir el fallo.
- `treeops`: `plan_paste` agrupa los pasos por (raíz del paso, `op`, `dst`, `allow_src`) en un único `FsOpReq.src: Vec`; cortar entre proyectos = un paso `Copy` por origen/raíz + un paso `Delete` con `after_copy: true` cuyo `src` se toma de lo que el paso anterior COPIÓ bien (`FsResult.items`).
- `plan_drop_many(root, &[rel], dst_dir, copy) -> Result<Option<Job>, String>`: error y lote entero rechazado si `dst` es uno de los elementos o desciende de una carpeta del lote (reutiliza `under`); al mover se omiten los ya presentes en `dst`; `Ok(None)` si no queda ninguno. `plan_drop` actual = caso de 1.
- `plan_delete_many(root, &[rel])` y `delete_prompt_many(root, names, any_dir)` (recuento, hasta 5 nombres + «y M más»; WSL: aviso de borrado definitivo; Windows: papelera con el diálogo `norecycle` existente). El llamador pasa las rutas ya reducidas con `minimal_roots` (la 76 lo aporta; aquí los planes reciben listas ya reducidas y, defensivamente, ignoran descendientes de otro elemento).
- `run_job`: informe agregado «K de N completados; fallaron: nombre — motivo» (hasta 3 nombres, resto al log) y lista de fallidos en el resultado para que la UI los deje seleccionados; con helper antiguo degrada a «K de N» con `items`. Cancelar el lote conserva lo hecho y lo informa.
- Conflictos: fase 1 reúne todos en `error.conflicts` (ya existente): una sola pregunta por lote; copiar/pegar usa `Copy` con sufijo «copia», sin pregunta.
**No incluye:** UI, menú, selección y `DragRow` (76/78); `pending_select` múltiple (78); mediciones NFR (79).

**Riesgos técnicos que Dev y QA deben cubrir**
1. `keep_going` cambia la semántica de la fase 2 y de la papelera por lote (R45): defecto `false`, helper antiguo degrada sin romper.
2. Cortar entre proyectos nunca borra lo no copiado (`after_copy`).
3. Ancestro + descendientes en el mismo lote no produce «no existe» (S170).
4. Rutas WSL/Windows por elemento con `Root::join`, `ClipItem`, `translate` (sin módulos nuevos).

**Criterios de aceptación**
- Given un lote con carpeta + 2 hijos, Then el plan opera solo sobre la carpeta y no hay error «no existe» (FR-60 AC1; S170).
- Given 3 archivos y 1 carpeta, When `plan_drop_many` mueve a otra carpeta, Then el contenido es idéntico por hash y el origen queda vacío; con `copy` los duplica (FR-59 AC1).
- Given destino igual a un elemento, descendiente de una carpeta del lote, o carpeta que ya contiene todos, Then se rechaza con mensaje (los dos primeros) o `Ok(None)` (el tercero) sin tocar nada (FR-59 AC4).
- Given un lote con un conflicto, Then `error.conflicts` produce una sola pregunta y `Job::replacing` reenvía (FR-59 AC5).
- Given cortar 5 elementos entre WSL y Windows, Then se copian y el origen se borra solo para lo copiado bien (FR-59 AC2; S181).
- Given un lote de movimiento con 1 elemento bloqueado (permiso denegado), Then 4 se mueven, `failures` trae 1 y el informe dice «4 de 5 completados; fallaron: …» (FR-62 AC3).
- Given cancelar un lote grande a mitad, Then lo hecho se conserva, el resto no se toca y se informa (FR-62 AC4).
- Given borrar 4 archivos en Windows, Then van a la papelera en una sola llamada; si falla el lote se atribuye el fallo por elemento (FR-60 AC3).
- Given `delete_prompt_many` con 7 nombres, Then muestra el recuento, 5 nombres y «y 2 más»; con una carpeta lo indica; WSL avisa de borrado definitivo (FR-60).
- Given un helper antiguo (sin `keep_going`), Then el protocolo sigue funcionando y la UI recibe «K de N» sin fallo (R45).
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny` y `no_literals`. NUNCA `cargo fmt`.
**Pruebas:** unitarias en `agm-core::treeops` (planes, agrupación, validación de destino, textos); de motor en `agm-fsops` y `agm-helper/tests/fsops.rs` (un elemento bloqueado, cancelación, ancestro, conflicto único) en WSL y en Windows real (papelera por lote, bloqueado por archivo abierto/permiso). Limpiar residuos de Windows (CLAUDE.md). QA FOCALIZADO ≤ 40 min (S84): diff + tests de los crates tocados + solo los riesgos no verificados por Dev; SIN mediciones NFR. QA valida contra PRD §2e y architecture §12.
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas.
**Notas de arquitectura:** §12.3, §12.4, R45.

## 🔗 Relacionado
[[76-seleccion-modelo-y-gestos]] · [[78-lotes-ui-menu-arrastre]] · [[79-cierre-v1-4-nfr]] · `docs/prd.md` §2e · `docs/architecture.md` §12
