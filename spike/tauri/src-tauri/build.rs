use std::{env, fs, path::PathBuf};
fn main() {
    tauri_build::build();
    // Copia el par ConPTY (NuGet Microsoft.Windows.Console.ConPTY) junto al exe de salida.
    let profile_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("target").join(env::var("PROFILE").unwrap());
    for f in ["conpty.dll", "OpenConsole.exe"] {
        match fs::copy(format!("conpty/{f}"), profile_dir.join(f)) { Ok(_) => {}, Err(e) => println!("cargo:warning=copia {f} a {:?}: {e}", profile_dir) }
    }
    println!("cargo:rerun-if-changed=conpty");
}
