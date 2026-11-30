// Incrusta el icono AGCIA (brand/icons/agcia.ico) como recurso ID 1 del .exe: lo usan el Explorador y GPUI
// (`load_icon` carga el recurso 1 para la clase de ventana, así que ventana y barra de tareas lo heredan).
fn main() {
    println!("cargo:rerun-if-changed=agcia.rc");
    println!("cargo:rerun-if-changed=../../brand/icons/agcia.ico");
    // Story 122: la UI (render/layout/paint recursivos de GPUI sobre el árbol de paneles) corre en el hilo principal, cuya pila
    // por defecto en MSVC es de 1 MB: con 6 paneles el build `dev` la desbordaba (0xc00000fd dentro del WndProc, que Windows
    // reporta como 0xc000041d o cuelga). Se reserva 16 MB (solo espacio de direcciones; se compromete bajo demanda).
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins=/STACK:16777216");
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("agcia.rc", embed_resource::NONE)
            .manifest_required()
            .unwrap();
    }
}
