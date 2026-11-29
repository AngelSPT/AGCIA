//! Story 87 (FR-76 AC1, R66): pánico inducido en un hilo secundario. El hook es global al proceso, por eso vive en su propio
//! binario de test (y en UN solo `#[test]`): en `lib` contaminaría a los demás tests.
use agm_core::diag::{
    install_panic_hook, lock_ok, panic_count, set_panic_notify, take_panic_notice,
};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

#[test]
fn hook_deja_traza_aviso_mutex_usable_y_sigue_vivo() {
    let logs = Arc::new(Mutex::new(Vec::<String>::new()));
    let l2 = logs.clone();
    let woke = Arc::new(AtomicU64::new(0));
    let w2 = woke.clone();
    set_panic_notify(Arc::new(move || {
        w2.fetch_add(1, Ordering::Relaxed);
    }));
    install_panic_hook(move |t| lock_ok(&l2).push(t.to_string()));
    let shared = Arc::new(Mutex::new(0));
    let s2 = shared.clone();
    let r = std::thread::Builder::new()
        .name("hilo-secundario".into())
        .spawn(move || {
            let _g = s2.lock().unwrap();
            panic!("inducido-87");
        })
        .unwrap()
        .join();
    assert!(r.is_err(), "el hilo muere pero el test (la app) sigue");
    {
        let v = lock_ok(&logs);
        assert_eq!(v.len(), 1);
        assert!(v[0].contains("inducido-87"), "{}", v[0]);
        assert!(v[0].contains("hilo-secundario"), "{}", v[0]);
        assert!(v[0].contains("diag87.rs"), "ubicación: {}", v[0]);
        assert!(v[0].lines().count() > 2, "traza: {}", v[0]);
    }
    assert!(take_panic_notice().unwrap().contains("inducido-87"));
    assert!(take_panic_notice().is_none());
    assert_eq!(woke.load(Ordering::Relaxed), 1);
    // el mutex envenenado sigue siendo usable con lock_ok
    *lock_ok(&shared) += 1;
    assert_eq!(*lock_ok(&shared), 1);
    // un segundo pánico también deja traza (el hook sigue instalado y no se bloquea)
    let r = std::thread::spawn(|| panic!("segundo")).join();
    assert!(r.is_err());
    assert_eq!(panic_count(), 2);
    assert_eq!(lock_ok(&logs).len(), 2);
}
