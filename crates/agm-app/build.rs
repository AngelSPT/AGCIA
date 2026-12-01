// Incrusta el icono AGCIA (brand/icons/agcia.ico) como recurso ID 1 del .exe: lo usan el Explorador y GPUI
// (`load_icon` carga el recurso 1 para la clase de ventana, así que ventana y barra de tareas lo heredan).
fn main() {
    embed_helper();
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

/// Story 110 (FR-87, S281): incrusta `assets/helper/agm-helper` (+ `.sha256` y `.version`, que genera
/// `scripts/embed-helper.sh`) en el exe. Sin helper: error en release (para no publicar un exe sin helper) salvo
/// `AGM_ALLOW_NO_HELPER=1`; en dev (y con la variable) se compila con un helper vacío y «Instalar» avisa que falta.
/// Se expone `cfg(agm_helper_embedded)` y `AGM_HELPER_DIR` (ruta absoluta de la carpeta) a `main.rs`.
fn embed_helper() {
    println!("cargo:rustc-check-cfg=cfg(agm_helper_embedded)");
    println!("cargo:rerun-if-env-changed=AGM_ALLOW_NO_HELPER");
    let dir =
        std::path::Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("assets/helper");
    for f in ["agm-helper", "agm-helper.sha256", "agm-helper.version"] {
        println!("cargo:rerun-if-changed=assets/helper/{f}");
    }
    let present = ["agm-helper", "agm-helper.sha256", "agm-helper.version"]
        .iter()
        .all(|f| dir.join(f).is_file());
    if present {
        println!("cargo:rustc-cfg=agm_helper_embedded");
        println!("cargo:rustc-env=AGM_HELPER_DIR={}", dir.display());
        return;
    }
    let allow = std::env::var("AGM_ALLOW_NO_HELPER").is_ok_and(|v| v == "1");
    let release = std::env::var("PROFILE").is_ok_and(|p| p == "release");
    if release && !allow {
        panic!("falta el helper embebido en crates/agm-app/assets/helper/: ejecuta scripts/embed-helper.sh (en WSL) antes de compilar en release, o fija AGM_ALLOW_NO_HELPER=1 para compilar sin él");
    }
    println!(
        "cargo:warning=agm-app compilado SIN helper embebido (ejecuta scripts/embed-helper.sh)"
    );
}
