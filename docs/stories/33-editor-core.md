# 33 — Núcleo del editor: documento, codificación y guardado seguro
**Objetivo:** un `Document` editable que conserva codificación y finales de línea, y un guardado atómico sin pérdida de datos, sin UI.
**Cubre:** FR-17 (núcleo), R11, S37.
**Dependencias:** 12, 14. Hito v1-08; puede ir en paralelo con casi cualquier otra.
**Alcance — incluye:**
- `agm-core::editor`: `Document { buffer: ropey::Rope (interno con \n), encoding, eol, final_newline, base_sha256, dirty }`; detección: BOM UTF-8/UTF-16 LE/BE conservada, UTF-8 válido sin BOM, si no Windows-1252 (`encoding_rs`) con aviso; NUL en los primeros 8 KiB o lectura truncada = solo lectura; tope editable 5 MiB.
- EOL dominante y salto final restaurados al guardar; archivo con finales mezclados se abre con aviso y solo se guarda normalizando tras confirmación (S37).
- Guardado Windows: temporal + `ReplaceFileW` (conserva atributos). Guardado WSL: `0x0B WriteFile` (`u32 LE hlen | JSON {path, expect_sha256?, create, eol_agnostic:true} | bytes`) → `0x8B WriteOk {size, sha256}` o `0x8F Error` (`conflict|perm|io`); el helper compara `expect_sha256`, escribe temporal en el mismo directorio, `fsync`, conserva modo y propietario, `rename` (sobre el destino de un symlink). Feature `"write_file"` en `HelloOk`.
- Nunca marcar limpio hasta recibir `WriteOk`.
- Casos en `tests/wsl_hostile.rs` para rutas hostiles en `WriteFile`.
**No incluye:** UI de edición, resaltado incremental (34).
**Criterios de aceptación**
- Given archivos UTF-8, UTF-8 con BOM, UTF-16 LE/BE, Windows-1252, CRLF, LF, sin salto final y mixtos, When abro y guardo sin editar, Then los bytes resultantes son idénticos (hash igual), salvo el mixto que exige confirmación.
- Given un archivo modificado por otro proceso tras abrirlo, When guardo, Then `conflict` y el archivo en disco no cambia.
- Given una caída simulada entre el temporal y el `rename`, Then el original queda intacto.
- Given un symlink, Then se escribe el destino y el enlace se conserva; un archivo sin permiso de escritura da `perm`.
- Given un archivo binario o > 5 MiB, Then solo lectura.
**Cómo verificar:** tests por codificación/EOL/concurrencia en `agm-core` y el helper; `cargo test --test wsl_hostile`; comparación de hashes.
**Notas de arquitectura:** §8.3, §4 (0x0B), R11.
