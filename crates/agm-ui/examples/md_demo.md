# Muestrario de md_view

Texto de párrafo con **negrita**, *cursiva*, ~~tachado~~, `código en línea` y un [enlace a un encabezado](#tablas), otro [a un archivo local](./md_demo.md) y uno [web](https://example.com/docs). Un [enlace peligroso](javascript:alert(1)) y un [archivo fuera de alcance](../../../../etc/passwd) no hacen nada.

## Encabezados

### Tercer nivel
#### Cuarto nivel
##### Quinto nivel
###### Sexto nivel

## Listas

- Elemento con **énfasis**
  - Anidado de segundo nivel
    - Tercer nivel con `código`
  - Otro anidado
- Segundo elemento con un párrafo largo que debería ajustarse a varias líneas dentro de la columna de lectura sin romper la sangría de la lista ni el marcador.

1. Primero
2. Segundo
3. Tercero con un texto algo más largo para comprobar la alineación del número

- [x] Tarea hecha
- [ ] Tarea pendiente
- [x] Otra hecha con `código`

## Citas

> Una cita sencilla con barra lateral de acento. Debe leerse como texto secundario y quedar diferenciada del cuerpo.
>
> Segundo párrafo de la cita con **negrita** y un [enlace](#listas).
>
> > Cita anidada.

## Código

```rust
use std::collections::HashMap;

/// Suma dos números.
pub fn suma(a: u32, b: u32) -> u32 {
    let m: HashMap<&str, u32> = HashMap::new();
    println!("{} {}", a, m.len()); // comentario
    a + b
}
```

```bash
#!/usr/bin/env bash
set -euo pipefail
echo "hola $HOME" | tr a-z A-Z
```

```
bloque sin lenguaje, una línea muy larga para comprobar el desplazamiento horizontal propio del bloque: 0123456789 0123456789 0123456789 0123456789 0123456789 0123456789 0123456789
```

## Tablas

| Atajo | Ámbito | Descripción | Número |
|:------|:------:|-------------|-------:|
| `Ctrl+Shift+T` | Global | Abre una carpeta en una pestaña nueva | 1 |
| `Alt+Z` | Visor | Activa o desactiva el ajuste de línea | 22 |
| `F1` | Global | Abre el menú **Ayuda** | 333 |

| Columna estrecha | Una columna con muchísimo texto que supera el tope de ancho por columna y por tanto debe ajustarse en varias líneas dentro de su celda sin ensanchar la tabla indefinidamente | Otra |
|---|---|---|
| a | b | c |

| A | B | C | D | E | F | G | H |
|---|---|---|---|---|---|---|---|
| 1111111111111111 | 2222222222222222 | 3333333333333333 | 4444444444444444 | 5555555555555555 | 6666666666666666 | 7777777777777777 | 8888888888888888 |

---

Fin del muestrario, con una regla encima y una imagen que no existe: ![logotipo ausente](no-existe.png)
