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
| 0x81 | H→C | Opened | vacío |
| 0x82 | H→C | Output | bytes leídos de la PTY (lecturas de hasta 256 KiB) |
| 0x83 | H→C | Exited | JSON `{"code":i64}` (tras EOF de la PTY; la sesión deja de existir) |

Entorno del hijo: `TERM=xterm-256color`, `COLORTERM=truecolor`. Si stdin se cierra, el helper mata todos los hijos y sale.
Un Open con fallo de arranque responde Exited `{"code":127}`.
