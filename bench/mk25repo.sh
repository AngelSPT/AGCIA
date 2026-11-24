#!/usr/bin/env bash
# Repo de prueba de la story 25 (árbol/visor/paleta): un fichero de cada tipo con icono, .gitignore y un archivo > 1 MB.
# Uso: bench/mk25repo.sh [destino]   (por defecto /tmp/dev25r). No toca nada fuera del destino.
set -euo pipefail
D="${1:-/tmp/dev25r}"
rm -rf "$D"
mkdir -p "$D"/src/modelo "$D"/config "$D"/docs "$D"/scripts "$D"/target/debug "$D"/tests
cd "$D"
printf 'target/\n*.log\n' > .gitignore
cat > src/main.rs <<'E'
//! Punto de entrada de la demo.
use std::collections::HashMap;

/// Suma dos números.
pub fn sumar(a: u32, b: u32) -> u32 {
    a + b
}

fn main() {
    let mut cuentas: HashMap<String, u32> = HashMap::new();
    cuentas.insert("canción".to_string(), sumar(1, 2));
    for (k, v) in &cuentas {
        println!("{k} = {v}"); // salida
    }
}
E
cp src/main.rs src/modelo/cancion.rs
cp src/main.rs src/modelo/artista.rs
cat > src/utils.py <<'E'
"""Utilidades de la demo."""
import json


def cargar(ruta: str) -> dict:
    with open(ruta, encoding="utf-8") as f:
        return json.load(f)  # lee el JSON


class Repositorio:
    TOPE = 10

    def __init__(self, items=None):
        self.items = items or []
E
cat > config/pom.xml <<'E'
<?xml version="1.0" encoding="UTF-8"?>
<project>
  <modelVersion>4.0.0</modelVersion>
  <artifactId>demo</artifactId>
  <version count="3">1.0</version>
</project>
E
printf '# Demo\n\nProyecto de prueba de la **story 25**.\n\n- árbol\n- visor\n- paleta\n' > README.md
printf '# Notas\n\nTexto de las notas.\n' > docs/notas.md
printf '[package]\nname = "demo"\nversion = "0.1.0"\n' > Cargo.toml
printf '{"a": 1, "b": [true, null, "x"]}\n' > data.json
printf '#!/usr/bin/env bash\necho hola\n' > scripts/run.sh
printf 'sin extension\n' > LICENSE
printf 'x\n' > target/debug/ignorado.rs
printf 'log\n' > depuracion.log
printf 'def test_a():\n    assert 1 + 1 == 2\n' > tests/test_utils.py
# > 1 MB (se trunca a MAX_BYTES en el visor)
python3 - <<'E'
linea = "linea de relleno para el aviso de truncado del visor, con texto largo suficiente\n"
open("docs/enorme.txt", "w").write(linea * 30000)
E
# BIG=1: además big/m1.rs de ~1,1 MB (36 000 líneas), el caso de la story 14 para medir la apertura en el visor
if [ "${BIG:-}" = 1 ]; then
  mkdir -p big
  python3 - <<'E'
bloque = 'use std::collections::HashMap;\n\n/// Doc\npub fn f(x: &str) -> Option<u32> {\n    let m: HashMap<String, u32> = HashMap::new();\n    for (k, v) in &m { println!("{k}={v}"); }\n    x.parse().ok() // fin\n}\n'
open("big/m1.rs", "w").write(bloque * 4500)
E
fi
echo "repo $D listo"
