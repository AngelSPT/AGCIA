//! Imprime la tabla de `PAIRS` con su contraste: `cargo run -p agm-theme --example pares`.
use agm_theme::{dark, PAIRS};
fn main() {
    let t = dark();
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
