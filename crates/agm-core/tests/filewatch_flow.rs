//! Story 68 (FR-50): flujo completo SIN GPUI sobre archivos reales: hub + vigilante del árbol (eventos de verdad),
//! comprobación de disco, política y debounce. Escenarios de los AC: eco del guardado, ráfagas, rename atómico,
//! carrera «editar mientras llega la lectura», recarga con y sin cambios, borrado y recreación.
//!   cargo test -p agm-core --test filewatch_flow
//! La variante con el helper WSL real es `#[ignore]` (necesita target/debug/agm-helper):
//!   cargo test -p agm-core --test filewatch_flow -- --include-ignored
use agm_core::editor::{self, Document};
use agm_core::filewatch::{
    self, Apply, Debounce, DiskStamp, Due, ExtState, FileWatchHub, Obs, Observed,
};
use agm_core::tree::{spawn_tree_full, HelperPool, Root};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const CAP: u64 = editor::EDIT_MAX + 1;

fn tmp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("agm-s68-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Modelo mínimo del visor: lo que `CodeView` guarda para decidir.
struct Sim {
    path: PathBuf,
    known: DiskStamp,
    ext: ExtState,
    ignored: Option<String>,
    dirty: bool,
    text: String,
    probes: usize,
}

impl Sim {
    fn open(path: &Path) -> Self {
        let doc = Document::load(
            &Root::Local {
                path: path.parent().unwrap().to_string_lossy().into(),
            },
            &path.to_string_lossy(),
            &HelperPool::with_spawner(Box::new(|_| unreachable!())),
        )
        .unwrap();
        Sim {
            path: path.into(),
            known: DiskStamp::of_sha(doc.base_sha256.as_deref().unwrap(), 0),
            ext: ExtState::Clean,
            ignored: None,
            dirty: false,
            text: doc.text(),
            probes: 0,
        }
    }

    /// Una comprobación (hilo de fondo) y su aplicación (hilo de UI) con el `dirty` de ese instante.
    fn check(&mut self) -> Apply {
        let obs = self.probe();
        self.apply(obs, self.dirty)
    }

    fn probe(&mut self) -> Observed {
        self.probes += 1;
        filewatch::observe_local(&self.path, Some(&self.known), CAP).unwrap()
    }

    fn apply(&mut self, obs: Observed, dirty_now: bool) -> Apply {
        let o = match &obs {
            Observed::Gone => Obs::Gone,
            Observed::Present { stamp, .. } => Obs::Present(stamp),
        };
        let (state, apply) = filewatch::decide(
            dirty_now,
            &self.known.sha256,
            self.ignored.as_deref(),
            &self.ext,
            o,
        );
        self.ext = state;
        if let Observed::Present {
            stamp,
            data,
            truncated,
        } = obs
        {
            match apply {
                Apply::Reload => {
                    let d = Document::from_bytes(data.as_ref().unwrap(), truncated, stamp.size);
                    self.text = d.text();
                    self.known = stamp;
                    self.ignored = None;
                }
                Apply::Nothing if stamp.sha256 == self.known.sha256 => self.known = stamp,
                _ => {}
            }
        }
        apply
    }

    /// Guardado propio (camino atómico real del editor): su sello pasa a ser lo conocido.
    fn save(&mut self, text: &str) {
        let ok = editor::save_local(&self.path, text.as_bytes(), Some(&self.known.sha256), false)
            .unwrap();
        self.known = DiskStamp::of_sha(&ok.sha256, ok.size);
        self.text = text.into();
        self.dirty = false;
        self.ext = ExtState::Clean;
        self.ignored = None;
    }
}

#[test]
fn limpio_se_recarga_con_cambio_externo_y_con_rename_atomico() {
    let d = tmp("a");
    let f = d.join("a.txt");
    std::fs::write(&f, "uno\ndos\n").unwrap();
    let mut s = Sim::open(&f);
    assert_eq!(s.check(), Apply::Nothing, "sin cambios no hace nada");
    std::fs::write(&f, "uno\ndos\ntres\n").unwrap();
    assert_eq!(s.check(), Apply::Reload);
    assert_eq!(s.text, "uno\ndos\ntres");
    // escritura atómica de otros programas (claude, editores): temporal + rename = modificación
    let tmpf = d.join(".a.txt.swp");
    std::fs::write(&tmpf, "nuevo\n").unwrap();
    std::fs::rename(&tmpf, &f).unwrap();
    assert_eq!(s.check(), Apply::Reload);
    assert_eq!(s.text, "nuevo");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn con_cambios_sin_guardar_no_se_pisa_y_mantener_ignora_solo_ese_cambio() {
    let d = tmp("b");
    let f = d.join("b.txt");
    std::fs::write(&f, "uno\n").unwrap();
    let mut s = Sim::open(&f);
    s.dirty = true;
    s.text = "mio\n".into();
    std::fs::write(&f, "externo 1\n").unwrap();
    assert_eq!(s.check(), Apply::Banner);
    assert_eq!(s.text, "mio\n", "el búfer no se altera");
    assert!(matches!(s.ext, ExtState::Changed(_)));
    // «Mantener los míos»
    if let ExtState::Changed(c) = &s.ext {
        s.ignored = Some(c.sha256.clone());
    }
    s.ext = ExtState::Clean;
    assert_eq!(
        s.check(),
        Apply::Nothing,
        "el mismo cambio no vuelve a avisar"
    );
    std::fs::write(&f, "externo 2\n").unwrap();
    assert_eq!(s.check(), Apply::Banner, "uno posterior sí");
    // y guardar sin confirmar chocaría: el hash esperado es el viejo (el guardado real da Conflict)
    assert!(matches!(
        editor::save_local(&f, b"mio\n", Some(&s.known.sha256), false),
        Err(editor::SaveError::Conflict(_))
    ));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn carrera_editar_mientras_llega_la_lectura_no_pierde_datos() {
    let d = tmp("c");
    let f = d.join("c.txt");
    std::fs::write(&f, "uno\n").unwrap();
    let mut s = Sim::open(&f);
    std::fs::write(&f, "externo\n").unwrap();
    let obs = s.probe(); // la lectura se hizo con el búfer limpio...
    s.dirty = true; // ...y el usuario tecleó antes de que llegue a la UI
    s.text = "uno + mi cambio\n".into();
    assert_eq!(
        s.apply(obs, s.dirty),
        Apply::Banner,
        "se decide con el dirty de aplicar, no el de leer"
    );
    assert_eq!(s.text, "uno + mi cambio\n");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn el_eco_del_propio_guardado_no_recarga_ni_avisa() {
    let d = tmp("d");
    let f = d.join("d.txt");
    std::fs::write(&f, "uno\n").unwrap();
    let mut s = Sim::open(&f);
    s.dirty = true;
    s.save("guardado por mi\n");
    for _ in 0..3 {
        assert_eq!(
            s.check(),
            Apply::Nothing,
            "el evento del guardado se descarta por hash"
        );
        assert_eq!(s.ext, ExtState::Clean);
    }
    assert!(
        s.known.mtime.is_some(),
        "tras la primera comprobación ya hay atajo por mtime/tamaño"
    );
    assert!(matches!(
        filewatch::observe_local(&f, Some(&s.known), CAP).unwrap(),
        Observed::Present { data: None, .. }
    ));
    // un cambio externo con el MISMO contenido tampoco produce nada visible
    std::fs::write(&f, "guardado por mi\n").unwrap();
    assert_eq!(s.check(), Apply::Nothing);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn borrar_conserva_y_recrear_limpio_recarga() {
    let d = tmp("e");
    let f = d.join("e.txt");
    std::fs::write(&f, "uno\n").unwrap();
    let mut s = Sim::open(&f);
    std::fs::remove_file(&f).unwrap();
    assert_eq!(s.check(), Apply::Gone);
    assert_eq!(s.ext, ExtState::Deleted);
    assert_eq!(s.text, "uno", "el búfer se conserva");
    assert_eq!(s.check(), Apply::Nothing, "el aviso se da una sola vez");
    // Guardar recrea (el visor pasa base = None / create = true)
    let ok = editor::save_local(&f, b"recreado\n", None, true).unwrap();
    assert_eq!(ok.size, 9);
    // reaparece con otro contenido: limpio, recarga
    assert_eq!(s.check(), Apply::Reload);
    assert_eq!(s.text, "recreado");
    assert_eq!(s.ext, ExtState::Clean);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn una_rafaga_de_100_escrituras_hace_una_o_dos_relecturas() {
    let d = tmp("f");
    let f = d.join("f.txt");
    std::fs::write(&f, "0\n").unwrap();
    let mut s = Sim::open(&f);
    let mut deb = Debounce::default();
    let t0 = Instant::now();
    let mut fires = 0;
    // 100 escrituras reales en ~100 ms simulados; el reloj del debounce se avanza a mano
    for i in 0..100u64 {
        std::fs::write(&f, format!("{i}\n")).unwrap();
        deb.hit(t0 + Duration::from_millis(i));
        if deb.due(t0 + Duration::from_millis(i)) == Due::Fire {
            fires += 1;
            s.check();
        }
    }
    let mut t = 100;
    while deb.pending() {
        t += 50;
        if deb.due(t0 + Duration::from_millis(t)) == Due::Fire {
            fires += 1;
            s.check();
        }
    }
    assert!((1..=2).contains(&fires), "relecturas: {fires}");
    assert_eq!(s.probes, fires);
    assert_eq!(s.text, "99", "el resultado final es la última escritura");
    let _ = std::fs::remove_dir_all(&d);
}

/// Eventos REALES del vigilante del árbol (en Linux: inotify por `agm-tree`; con helper: su `watch`) hasta el hub.
fn eventos_reales(root: Root, pool: Arc<HelperPool>, dir: &Path) {
    let f = dir.join("w.txt");
    std::fs::write(&f, "uno\n").unwrap();
    let hub = FileWatchHub::for_root(&root);
    hub.set(1, Some(&f.to_string_lossy()));
    let h = spawn_tree_full(root, pool, Arc::new(|| {}), None, Some(hub.on_paths()));
    std::thread::sleep(Duration::from_millis(1500)); // el vigilante se arma tras el primer listado
    let wait = |what: &str| {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(5) {
            let got = hub.take();
            if !got.is_empty() {
                println!("[{what}] evento tras {} ms", t.elapsed().as_millis());
                assert_eq!(got, vec![f.to_string_lossy().to_string()]);
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("{what}: sin evento del vigilante en 5 s");
    };
    std::fs::write(&f, "dos\n").unwrap();
    wait("modificación");
    std::thread::sleep(Duration::from_millis(300));
    hub.take();
    let tmpf = dir.join(".w.txt.tmp");
    std::fs::write(&tmpf, "tres\n").unwrap();
    std::fs::rename(&tmpf, &f).unwrap();
    wait("temporal+rename");
    std::thread::sleep(Duration::from_millis(300));
    hub.take();
    std::fs::remove_file(&f).unwrap();
    wait("borrado");
    drop(h);
}

#[test]
fn el_vigilante_local_entrega_modificacion_rename_y_borrado_al_hub() {
    let d = tmp("g");
    eventos_reales(
        Root::Local {
            path: d.to_string_lossy().into(),
        },
        HelperPool::with_spawner(Box::new(|_| unreachable!())),
        &d,
    );
    let _ = std::fs::remove_dir_all(&d);
}

#[cfg(unix)]
#[test]
#[ignore = "requiere target/debug/agm-helper"]
fn el_helper_wsl_entrega_modificacion_rename_y_borrado_al_hub() {
    let bin = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/debug/agm-helper").to_string();
    let d = tmp("h");
    let pool = HelperPool::with_spawner(Box::new(move |_| {
        agm_core::helper_client::HelperClient::spawn_isolated(&bin, "s68")
    }));
    eventos_reales(
        Root::Wsl {
            distro: "X".into(),
            path: d.to_string_lossy().into(),
        },
        pool,
        &d,
    );
    let _ = std::fs::remove_dir_all(&d);
}
