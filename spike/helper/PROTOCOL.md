# Protocolo agm-helper (stdio, binario)

`agm-helper --stdio` multiplexa N PTYs Linux por stdin/stdout. Sin JSON en la ruta caliente (Input/Output son bytes crudos).

Trama (ambos sentidos): `u8 tipo | u32 LE id_sesión | u32 LE longitud | payload` (cabecera 9 bytes).
El id lo elige el cliente (único por proceso helper).

| Tipo | Dir | Nombre | Payload |
|---|---|---|---|
| 0x01 | C→H | Open | JSON `{"cols":u16,"rows":u16,"cwd":str|null,"argv":[str...]}` (argv vacío = shell por defecto) |
| 0x02 | C→H | Input | bytes a escribir en la PTY |
| 0x03 | C→H | Resize | JSON `{"cols":u16,"rows":u16}` |
| 0x04 | C→H | Close | vacío (mata el hijo) |
| 0x05 | C→H | ListTree | JSON `{"path":str,"hidden":bool=true,"batch":u32=4000}`; el id es el de la petición (espacio de ids propio del cliente) |
| 0x06 | C→H | Watch | JSON `{"path":str}`; id = id de la suscripción |
| 0x07 | C→H | Unwatch | vacío |
| 0x81 | H→C | Opened | vacío |
| 0x82 | H→C | Output | bytes leídos de la PTY (lecturas de hasta 256 KiB) |
| 0x83 | H→C | Exited | JSON `{"code":i64}` (tras EOF de la PTY; la sesión deja de existir) |
| 0x84 | H→C | TreeBatch | lote de entradas (ver abajo) |
| 0x85 | H→C | TreeDone | JSON `{"count":n,"ms":f}` (`ms` = tiempo del walk dentro de WSL medido por el helper) |
| 0x86 | H→C | FsEvent | JSON `{"kind":"create"\|"modify"\|"remove"\|"rename"\|"other","paths":[str]}` (rutas absolutas Linux) |

Entorno del hijo: `TERM=xterm-256color`, `COLORTERM=truecolor`. Si stdin se cierra, el helper mata todos los hijos y sale.
Un Open con fallo de arranque responde Exited `{"code":127}`.

## Árbol de archivos y cambios (punto 5 del spike)
- **ListTree**: el helper recorre `path` en un hilo propio con el crate `ignore` (respeta `.gitignore`; `.git` excluido; `hidden:true` incluye ficheros ocultos; sin `.gitignore` global; orden por nombre), así que no bloquea las PTY. Responde con N tramas **TreeBatch** (hasta `batch` entradas cada una, por defecto 4000, en orden DFS) y una **TreeDone**. No hay ack ni cancelación; varias peticiones pueden ir en paralelo con ids distintos.
- Entrada de TreeBatch (concatenadas): `u8 flags` (bit 0 = directorio) | `u16 LE profundidad` (0 = hijos directos de `path`) | `u16 LE longitud del nombre` | nombre UTF-8 (solo el último componente; se trunca a 65535 B).
- **Watch**: suscripción **recursiva** con inotify (crate `notify` 8, `RecommendedWatcher`) sobre `path`; cada evento llega como **FsEvent** con el id de la suscripción. Se descartan los `Access` y las rutas bajo `/.git/`. **Limitación**: registra un watch por directorio *incluidos los ignorados por `.gitignore`* (en el fixture son 1056 directorios; `node_modules` real puede agotar `fs.inotify.max_user_watches`, 524288 en esta máquina). Un producto real debería construir la lista de directorios con `ignore` y suscribir solo esos.
- CLI sin transporte para medir: `agm-helper --list RUTA [reps]` (listado puro) y `agm-helper --watch-test DIR [reps]` (crear fichero → evento inotify dentro del proceso).
