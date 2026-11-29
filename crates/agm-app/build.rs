// Incrusta el icono AGCIA (brand/icons/agcia.ico) como recurso ID 1 del .exe: lo usan el Explorador y GPUI
// (`load_icon` carga el recurso 1 para la clase de ventana, así que ventana y barra de tareas lo heredan).
fn main() {
    println!("cargo:rerun-if-changed=agcia.rc");
    println!("cargo:rerun-if-changed=../../brand/icons/agcia.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("agcia.rc", embed_resource::NONE)
            .manifest_required()
            .unwrap();
    }
}
