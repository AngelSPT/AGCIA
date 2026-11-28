# 81 — Enlaces de ruta: STAT aditivo, cwd del panel y resolvedor con caché
**Objetivo:** Infraestructura de existencia para v1.5: `STAT_REQ/DATA` (feature `stat`) en el helper, `TmuxOp::Cwd` (`pane_current_path` + `$HOME`), `HelperClient`/`HelperPool::stat/cwd` y el `LinkResolver` con caché, un trabajo en vuelo por panel y fallbacks para helper antiguo y para Windows sin helper. Nada bloquea el hilo de UI.
**Cubre:** FR-65 (resolución, existencia asíncrona, AC2/3/6), FR-70 AC4 (1 en vuelo) · S183, S184.
**Referencias:** architecture §13.3; S192, S193, S194; R51, R52, R56.
**Dependencias:** —
**Paralelizable con:** 80 (ola 1). **Única coincidencia**: la línea `mod linkcheck;` en `crates/agm-core/src/lib.rs` (una línea cada una).
**Archivos a tocar (81):** `crates/agm-proto/src/lib.rs`, `crates/agm-helper/src/main.rs`, `crates/agm-helper/src/stat.rs` (nuevo), `crates/agm-helper/src/tmux.rs`, `crates/agm-core/src/helper_client.rs`, `crates/agm-core/src/tree.rs` (`HelperPool::stat/cwd`), `crates/agm-core/src/tmuxscroll.rs` (`TmuxOp::Cwd`, `tmux_scroll_args`, `TmuxOps::cwd`), `crates/agm-core/src/linkcheck.rs` (nuevo: `LinkResolver`), `crates/agm-core/src/lib.rs` (solo `mod linkcheck;`).
**No tocar (son de la 80):** `termlink.rs`, `shellopen.rs`, `agm-core/Cargo.toml`, `agm-ui/src/tabs.rs`, `code_view.rs`. Ni `term_view.rs` (82).
**Alcance — incluye:**
- `agm-proto`: `STAT_REQ = 0x13` (`StatReq{paths: Vec<String>}`, ≤ 64, solo POSIX absolutas) y `STAT_DATA = 0x93` (`StatData{items: Vec<StatItem{k, size}>}`, `k`: 0 no existe, 1 archivo, 2 carpeta, 3 otro; mismo orden; `metadata` que sigue symlinks); `FEATURE_STAT = "stat"` en `HelloOk`. `PROTO_VERSION` no sube; test de compatibilidad como el de `tmux` (línea ~975).
- `agm-helper/stat.rs`: hilo por petición, tope 2 s global, `busy` si hay > 4 en curso (patrón `Slot` de `tmux.rs`); rechaza rutas no absolutas o > 64.
- `TmuxOp::Cwd` aditivo (`#[serde(tag="op")]`): `tmux_scroll_args` genera `display-message -p -t =<sesión>: '#{pane_current_path}'`; el helper antepone `\t$HOME` de su entorno. Helper con `tmux` pero sin `Cwd`: `ERROR invalid` → degrada a la raíz del proyecto sin `~`. `TmuxOps::cwd: Arc<dyn Fn() -> Option<(String,String)>>` junto a `for_session` (por helper o, degradado, por `wsl.exe`). Sin tmux (ConPTY), solo raíz.
- `HelperClient::stat(paths)` y `HelperPool::stat/cwd`.
- `LinkResolver` (por panel; estado del lado de `agm-core`, sin GPUI): `cache: HashMap<String,(Kind,Instant)>` con TTL 10 s (existe) / 3 s (no existe), ≤ 256 entradas (se vacía al llenarse); `cwd` cacheado 5 s, invalidable (`invalidate_cwd()`, que la 82 llamará al pulsar Intro) y renovado al empezar un hover tras > 5 s; **un solo trabajo en vuelo + el último en cola**; el trabajo hace `cwd` (si falta) y un lote `STAT`; el resultado lleva `seq` y uno viejo solo calienta la caché. API síncrona y no bloqueante: `lookup(&[Resolved]) -> Verdict{Known(Kind, idx)|Pending|Unknown}` + `submit(...)`, con un canal/callback de «resultado listo» para que la 82 haga `cx.spawn`.
- Fallbacks: helper antiguo sin `stat` → `READ_FILE{max: 0}` en serie y como mucho 4 candidatos (`noent` → no existe; `io` → carpeta; OK → archivo); sin helper (proyecto en Windows sin WSL) → `std::fs::metadata` en hilo de fondo sobre la ruta convertida con `model::to_windows`. Aviso único en el log (no toast) si falta `stat`/`Cwd` (R56).
**No incluye:** gramática ni `Target` (80); gesto, hover, `pending_open` y render (82); invalidación por Intro (82); medición de rendimiento (83).

**Riesgos técnicos que Dev y QA deben cubrir**
1. E/S lenta o colgada (`/mnt/c`, UNC, helper ocupado; R52): el frame nunca espera; tope 2 s; `busy`; cola de 1; lote ≤ 64.
2. Helper antiguo sin `stat`/`Cwd` (R56): `invalid` se interpreta como degradación, no como error fatal; fallback con ≤ 4 candidatos.
3. `pane_current_path` no es el cwd lógico (R51) y su coste en modo degradado (`wsl.exe` 0,1–0,5 s): caché 5 s, se prueba también la raíz; si falla, solo raíz.
4. Compatibilidad del protocolo: un helper nuevo con cliente viejo y viceversa; `PROTO_VERSION` intacto. **Windows real** con el helper instalado (nuevo) y con el antiguo.

**Criterios de aceptación**
- Given una lista de rutas (archivo, carpeta, inexistente, symlink a archivo, otro), When se envía `STAT_REQ`, Then `STAT_DATA` responde `k` correcto en el mismo orden (FR-65 AC2; S192).
- Given > 64 rutas o una no absoluta, Then el helper responde error acotado sin colgarse.
- Given un helper con `tmux` sin `Cwd`, Then `ERROR invalid` y el resolvedor usa solo la raíz sin `~` (S193; R56); con helper nuevo, `cwd` devuelve `pane_current_path` y `$HOME`.
- Given una relativa que existe en el cwd del panel y en la raíz, Then el veredicto elige la del cwd (FR-65 AC3).
- Given una ruta inexistente o una carpeta pedida como archivo, Then el veredicto es «no existe»/carpeta y no se marca como archivo (FR-65 AC2).
- Given un helper lento (retardo artificial de 2 s), When se consulta, Then `lookup` devuelve `Pending` al instante y el hilo de UI no espera (FR-65 AC6; R52); a lo sumo 1 trabajo en vuelo + 1 en cola (FR-70 AC4).
- Given la caché, Then respeta TTL 10 s/3 s y ≤ 256 entradas; un resultado con `seq` viejo no se entrega, solo calienta la caché.
- Given un helper antiguo, Then el fallback `READ_FILE{max:0}` clasifica archivo/carpeta/inexistente con ≤ 4 candidatos; sin helper, `fs::metadata` en hilo de fondo.
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y los pares de contraste (NFR-8). NUNCA `cargo fmt`.
- Given que termina cada prueba en Windows, Then se borran la copia de `scripts/sync-win.sh`, su `target\`, ejecutables, `%TEMP%\agm-*` y los helpers de prueba (CLAUDE.md); tras fusionar se borra el `target/` del worktree.
**Pruebas:** unitarias de protocolo (serde, orden, límites, compatibilidad), de `stat.rs`/`tmux.rs` (carpetas temporales, symlinks), de `LinkResolver` (TTL, desalojo, cola, `seq`, helper lento falso, helper antiguo falso) y de `tmux_scroll_args` para `Cwd`. Windows real: `stat` y `cwd` contra un helper instalado y contra el antiguo, con una ruta en `/mnt/c`. QA FOCALIZADO ≤ 40 min (S84): diff + documentos + solo los criterios de riesgo no verificados por Dev; SIN mediciones de rendimiento (solo la 83). QA valida contra PRD §2f y architecture §13, no solo que funcione.
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas.
**Notas de arquitectura:** §13.3, R51, R52, R56.

## 🔗 Relacionado
[[79-cierre-v1-4-nfr]] · [[80-enlaces-detector-y-apertura]] · [[82-enlaces-gesto-terminal]] · [[83-cierre-v1-5-nfr]] · `docs/prd.md` §2f · `docs/architecture.md` §13
