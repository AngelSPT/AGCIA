//! Imprime la tabla de `PAIRS` con su contraste: `cargo run -p agm-theme --example pares [oscuro|claro|vscode|arcilla|tierra|mans-best-friend|data|teselia|musu]`.
use agm_theme::{BUILTIN, PAIRS};
fn main() {
    let arg = std::env::args().nth(1).unwrap_or_default();
    let (nombre, t) = match arg.as_str() {
        "claro" | "light" => ("claro", BUILTIN[1]),
        "vscode" => ("vscode", BUILTIN[2]),
        "arcilla" | "clay" => ("arcilla", BUILTIN[3]),
        "tierra" | "earth" => ("tierra", BUILTIN[4]),
        "mans-best-friend" => ("mans-best-friend", BUILTIN[5]),
        "data" => ("data", BUILTIN[6]),
        "teselia" => ("teselia", BUILTIN[7]),
        "musu" => ("musu", BUILTIN[8]),
        _ => ("oscuro", BUILTIN[0]),
    };
    println!("tema: {nombre}");
    for p in PAIRS {
        println!(
            "{:?} | {:?} | {:06X} | {:06X} | {:?} | {:.2}",
            p.fg,
            p.bg,
            t.get(p.fg),
            t.get(p.bg),
            p.min,
            p.ratio(t)
        );
    }
    println!("{} pares", PAIRS.len());
}
