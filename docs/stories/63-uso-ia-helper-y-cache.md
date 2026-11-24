# 63 — Uso de IA: indexador de transcripts en el helper (sin UI)
**Objetivo:** Calcular métricas de uso desde `~/.claude/projects/*/*.jsonl` con caché incremental y sin guardar texto.
**Cubre:** FR-46 (datos).
**Dependencias:** —.
**Paralelizable con:** cualquier story de la cadena Y (no toca UI; solo `agm-helper`/`agm-proto`).
**Archivos a tocar:** `crates/agm-helper/src/{usage(nuevo),main}.rs`, `crates/agm-proto/src/lib.rs`, `crates/agm-core/src/helper_client.rs`
**Alcance — incluye:**
- `agm-helper/src/usage.rs`: trama `0x10 UsageReq{range,since_ms}` → `0x90 UsageData` + `0x91 UsageProgress`; feature `usage` en `HelloOk` (sin subir `PROTO_VERSION`).
- Parser tolerante (solo `type`, `timestamp`, `message.model`, `message.usage.*`), ignora `<synthetic>`, incluye subagentes; agregados por hora × modelo × agente; tiempo de agente con hueco máx. 5 min y concurrencia máx. (S120/S121).
- Caché `~/.cache/agcia/usage-v1.bin` por archivo (tamaño/mtime/offset), solo lee bytes añadidos; hilos ≤ 2, cancelable; trait `UsageSource` con detección de Codex/Gemini (degradado silencioso).
- Fixture JSONL conocido y tests.
**No incluye:** cualquier UI; coste en dinero (fuera, S32d).

**Riesgos técnicos que Dev y QA deben cubrir**
1. Privacidad: el esquema de caché no tiene campos de texto (test sobre el binario).
2. Rendimiento con ≥ 1 GB (R31): streaming por líneas, sin cargar archivos enteros.
3. Líneas truncadas/corruptas al final del archivo (escritura en curso).

**Criterios de aceptación**
- Given el fixture, Then tokens, turnos, modelos y tiempos coinciden exactamente con lo esperado; `<synthetic>` excluido y subagentes incluidos.
- Given reabrir, Then solo se leen los bytes añadidos (contador de bytes leídos en test).
- Given la caché, Then no contiene texto de mensajes (test de cadenas del fichero).
- Given sin Codex/Gemini, Then no hay error; con logs de ejemplo, aparecen como agentes.
- Given helper sin la feature, Then el cliente recibe «reinstala el helper».
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y los pares de contraste de `agm-theme` (NFR-8) si se añaden tokens.
- Given que termina cada prueba/compilación en Windows, Then se borran la copia de `scripts/sync-win.sh`, sus `target\`, ejecutables, capturas/logs sueltos y `%TEMP%\agm-*` (CLAUDE.md); tras fusionar se borra el `target/` del worktree WSL.
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas. QA FOCALIZADO (S84): diff + tests de los crates tocados + solo los criterios de riesgo no verificados por Dev; SIN mediciones NFR ni repetir el e2e del Dev (las mide la story 66). QA valida contra el PRD §2c y architecture §10, no solo que funcione.
**Notas de arquitectura:** §10.5b (S107), R29, R31.

## 🔗 Relacionado
[[27-git-y-agentes-helper]] · `docs/prd.md` §2c · `docs/architecture.md` §10
