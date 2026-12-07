//! QA 159: `busy` REAL del helper (2 capturas en vuelo) con un `tmux` falso y lento en el PATH del helper; el `SearchModel`
//! reintenta con `poll`/`next_wake` hasta lograrlo. Helper aislado (HOME y XDG temporales); nunca toca tmux ni estado reales.
#![cfg(unix)]
use agm_core::helper_client::HelperClient;
use agm_core::termsearch::{classify, Applied, Fail, SearchModel, DEBOUNCE};
use agm_core::tree::HelperPool;
use agm_proto::CaptureReq;
use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn req(session: &str, q: &str) -> CaptureReq {
    CaptureReq {
        socket: "agm-qa159-fake".into(),
        session: session.into(),
        query: q.into(),
        case_sensitive: false,
    }
}

#[test]
fn busy_real_se_reintenta_y_acaba_en_exito() {
    let d = tempfile::tempdir().unwrap();
    let home = d.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let bindir = d.path().join("bin");
    std::fs::create_dir_all(&bindir).unwrap();
    let p = bindir.join("tmux");
    std::fs::write(
        &p,
        "#!/bin/sh\nsleep 1\ncase \"$3\" in capture-pane) printf 'uno\\nAGUJA\\n';; display-message) echo 0;; esac\n",
    )
    .unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    // Un único test en este binario: el entorno lo heredan helper y tmux falso.
    std::env::set_var("HOME", &home);
    std::env::set_var("PATH", format!("{}:/usr/bin:/bin", bindir.display()));
    std::env::remove_var("TMUX");
    let bin = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/debug/agm-helper");
    if !std::path::Path::new(bin).exists() {
        let st = std::process::Command::new("cargo")
            .args(["build", "-p", "agm-helper"])
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .status()
            .unwrap();
        assert!(st.success());
    }
    let pool = Arc::new(HelperPool::with_spawner(Box::new(move |_| {
        HelperClient::spawn_isolated(bin, "qa159")
    })));
    // Dos capturas lentas ocupan los 2 huecos.
    let hs: Vec<_> = ["a", "b"]
        .iter()
        .map(|s| {
            let (pool, s) = (pool.clone(), s.to_string());
            std::thread::spawn(move || pool.capture("t", &req(&s, "aguja")))
        })
        .collect();
    std::thread::sleep(Duration::from_millis(400));
    // El modelo pide una tercera: busy → reintento con espera → éxito al liberarse un hueco.
    let mut s = SearchModel::new();
    let t0 = Instant::now();
    s.set_query("aguja", t0);
    let mut r = loop {
        let now = Instant::now();
        if let Some(r) = s.poll(now) {
            break r;
        }
        std::thread::sleep(s.next_wake(now).unwrap_or(DEBOUNCE));
    };
    let mut busy = 0;
    let total = loop {
        let res = pool
            .capture("t", &r.to_proto("agm-qa159-fake", "c"))
            .map_err(|e| classify(&e));
        if matches!(res, Err(Fail::Busy)) {
            busy += 1;
        }
        match s.apply(r.seq, res, Instant::now()) {
            Applied::Ok { total } => break total,
            Applied::Retry(w) => {
                assert!(busy <= 5, "demasiados reintentos");
                std::thread::sleep(w);
                r = s.poll(Instant::now()).expect("reintento vencido");
            }
            o => panic!("{o:?}"),
        }
    };
    assert!(busy >= 1, "debía haber visto busy real");
    assert_eq!(total, 1);
    assert_eq!(s.status_text(), "1/1");
    for h in hs {
        assert!(h.join().unwrap().is_ok());
    }
}
