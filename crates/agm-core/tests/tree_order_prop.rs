//! FR-33 (S66) — prueba de propiedad: tras N operaciones aleatorias (crear/borrar/renombrar archivos y carpetas con
//! mayúsculas, ñ, espacios y `.gitignore`) el árbol mantenido con refrescos incrementales (`splice_dir`) es idéntico al
//! listado completo (`list_local`), y ambos están en el orden del comparador único (`agm_tree::order` no cambia nada).
//! PRNG xorshift con semilla fija: reproducible, sin dependencias.
use agm_core::tree::{list_local, splice_dir};
use agm_proto::TreeEntry;
use std::path::{Path, PathBuf};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

const NAMES: &[&str] = &[
    "a",
    "A",
    "b",
    "B",
    "z",
    "Z",
    "ñ",
    "Ñ",
    "n",
    "a b",
    "A b",
    "b.txt",
    "B.TXT",
    "a.rs",
    ".gitignore",
    ".env",
    "src",
    "Src",
    "lib",
    "x_y",
    "X-Y",
];

fn all_dirs(root: &Path) -> Vec<PathBuf> {
    let mut v = vec![root.to_path_buf()];
    let mut i = 0;
    while i < v.len() {
        if let Ok(rd) = std::fs::read_dir(&v[i]) {
            for e in rd.flatten() {
                if e.file_type().is_ok_and(|t| t.is_dir()) && e.file_name() != ".git" {
                    v.push(e.path());
                }
            }
        }
        i += 1;
    }
    v
}

fn assert_sorted(v: &[TreeEntry], ctx: &str) {
    let mut w = v.to_vec();
    agm_tree::order(&mut w);
    assert_eq!(w, v, "fuera de orden: {ctx}");
}

fn run(seed: u64, ops: usize) {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    let mut rng = Rng(seed);
    let mut tree = list_local(&root);
    for step in 0..ops {
        let dirs = all_dirs(&root);
        let dir = dirs[rng.below(dirs.len())].clone();
        let name = NAMES[rng.below(NAMES.len())];
        let target = dir.join(name);
        let mut dirty: Vec<PathBuf> = vec![dir.clone()];
        let mut full = false;
        match rng.below(6) {
            0 | 1 => {
                if !target.exists() {
                    let _ = std::fs::write(&target, "x");
                    full |= name == ".gitignore";
                }
            }
            2 => {
                if !target.exists() {
                    let _ = std::fs::create_dir(&target);
                }
            }
            3 => {
                if target.is_dir() {
                    let _ = std::fs::remove_dir_all(&target);
                } else if target.exists() {
                    let _ = std::fs::remove_file(&target);
                    full |= name == ".gitignore";
                }
            }
            4 => {
                let to_dir = dirs[rng.below(dirs.len())].clone();
                let to = to_dir.join(NAMES[rng.below(NAMES.len())]);
                // no mover una carpeta dentro de sí misma ni pisar un destino existente
                if target.exists()
                    && !to.exists()
                    && !to_dir.starts_with(&target)
                    && std::fs::rename(&target, &to).is_ok()
                {
                    dirty.push(to_dir);
                    full |=
                        name == ".gitignore" || to.file_name().is_some_and(|n| n == ".gitignore");
                }
            }
            _ => {
                // regla de ignore que cambia lo visible (forma parte del refresco completo)
                let _ = std::fs::write(
                    root.join(".gitignore"),
                    if rng.below(2) == 0 {
                        "Src/\n*.TXT\n"
                    } else {
                        "lib\nx_y\n"
                    },
                );
                full = true;
            }
        }
        if full || !dirty.iter().all(|d| splice_dir(&mut tree, &root, d)) {
            tree = list_local(&root);
        }
        let expected = list_local(&root);
        assert_eq!(
            tree, expected,
            "semilla {seed}, paso {step}: refresco incremental != listado completo"
        );
        assert_sorted(&expected, &format!("semilla {seed}, paso {step}"));
    }
}

#[test]
fn incremental_igual_a_completo_con_operaciones_aleatorias() {
    for seed in [
        0x9E37_79B9_7F4A_7C15u64,
        0xDEAD_BEEF_CAFE_F00D,
        0x1234_5678_9ABC_DEF1,
        42,
    ] {
        run(seed, 150);
    }
}

#[test]
fn orden_de_carpetas_primero_sin_mayusculas() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path();
    for f in ["b.txt", "a.rs"] {
        std::fs::write(p.join(f), "").unwrap();
    }
    for d in ["A", "B", "z", ".git"] {
        std::fs::create_dir(p.join(d)).unwrap();
    }
    let names: Vec<String> = list_local(p).into_iter().map(|e| e.name).collect();
    // `.git` lo excluye el walker; el ejemplo completo con `.git` se prueba en el comparador (agm-tree/order.rs)
    assert_eq!(names, ["A", "B", "z", "a.rs", "b.txt"]);
}
