# 110 — Helper autoinstalable
**Objetivo:** El helper de Linux va embebido en el exe y «Actualizar helper»/«Instalar hooks» lo instalan en la distro con un clic.
**Cubre:** FR-87 · S218, S281–S283.
**Referencias:** architecture §16 (16.2, 16.4 riesgos R75–R88, 16.5 supuestos S273–S290); PRD §2h.
**Dependencias:** —.
**Paralelizable con:** 112.
**Archivos a tocar:** `scripts/embed-helper.sh` (nuevo), `agm-app/build.rs` + `Cargo.toml` (feature `embed-helper`), `.gitignore`, `agm-core/src/helper_install.rs`, `agm-core/src/wslprobe.rs` (reusar `WslRun`), `agm-ui/src/tabs/menus.rs` (Ayuda), banda no modal.
**No tocar:** `agm-helper` (no cambia), `agm-proto`, `scripts/install-helper.sh` (se conserva).
**Alcance — incluye:**
- `embed-helper.sh` compila en WSL (musl, o gnu si falta) y deja binario + `sha256` + `version` en `agm-app/assets/helper/` (no versionados); `build.rs` incrusta y falla en release si falta (salvo `AGM_ALLOW_NO_HELPER=1`).
- `helper_install`: comparar `HelloOk.helper_version`; instalar por stdin con guion fijo `wsl.exe -d <d> --exec sh -c '<guion>' sh <destino>` (mktemp en el mismo dir, `sha256sum`, `chmod 755`, `mv -f`), `uname -m` x86_64, `--version` posterior, reconexión del pool; «Instalar hooks» = `install-hooks --helper`.
- Banda no modal ante helper ausente/antiguo con versiones; nunca instalación silenciosa ni matar procesos; errores accionables con el helper previo intacto.
**No incluye:** No incluye: descarga por red, otras arquitecturas, auto-actualización silenciosa, firmas.

**Riesgos técnicos que Dev y QA deben cubrir**
1. Inyección por rutas/nombres (todo por argumentos posicionales; `wsl_hostile.rs`).
2. glibc/arquitectura (R81); versiones mezcladas (R82).
3. Probar en Windows real con distro apagada.

**Criterios de aceptación**
- Given helper ausente, When clic en «Instalar», Then el árbol WSL funciona sin reiniciar (FR-87 AC1).
- Given helper antiguo, Then la banda muestra ambas versiones y «Actualizar» deja la embebida (AC2).
- Given escritura denegada o `sha256` distinto (doble `WslRun`), Then mensaje accionable y helper previo intacto (AC3).
- Given `install-hooks`, Then hace copia `settings.json.agm-bak` y es idempotente.
- Given `scripts/install-helper.sh`, Then sigue funcionando (AC4).
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y contrastes (NFR-8) en todos los temas disponibles. NUNCA `cargo fmt` (S248).
- Given que termina la prueba en Windows, Then se borran la copia de `scripts/sync-win.sh`, su `target\`, ejecutables y temporales (CLAUDE.md); tras fusionar se borra el `target/` del worktree.
**Pruebas:** Unitarias con `WslRun` doble (éxito/sha/permisos/arquitectura/timeout) + manual en Windows real. QA FOCALIZADO ≤ 40 min (S84). Si no cabe, dividir en 110 (core) y 110b (UI/banda) sin cambiar contratos.
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas.
**Notas de arquitectura:** §16, FR FR-87.

## 🔗 Relacionado
[[architecture]] §16 · `docs/prd.md` §2h
