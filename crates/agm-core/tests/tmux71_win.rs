//! Story 71 (FR-54, R36/R37) en Windows REAL: `Query` y `Goto` por el pool de la distro (helper con la feature `tmux`) frente al
//! modo degradado por `wsl.exe`, con latencias. Servidor tmux con socket propio (`agm-d71-win-*`, nunca los del usuario) que se
//! mata al terminar. Requiere `--features test-hooks` y `AGM_HELPER_BIN=/ruta/WSL/agm-helper` (helper AISLADO, no el instalado);
//! sin ellos se omite con aviso. Uso: `cargo test -p agm-core --features test-hooks --test tmux71_win -- --nocapture`.
#![cfg(windows)]
use agm_core::tmuxscroll::{ScrollRoute, TmuxOp};
use agm_core::tree::HelperPool;
use std::process::Command;
use std::time::{Duration, Instant};

fn distro() -> String {
    std::env::var("AGM_DISTRO").unwrap_or_else(|_| "Ubuntu".into())
}
fn wsl_tmux(sock: &str, args: &[&str]) -> bool {
    Command::new("wsl.exe")
        .args(["-d", &distro(), "--exec", "tmux", "-L", sock])
        .args(args)
        .output()
        .is_ok_and(|o| o.status.success())
}
fn pct(v: &mut [f64], p: f64) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[((v.len() - 1) as f64 * p / 100.0).round() as usize]
}

struct Srv(String);
impl Drop for Srv {
    fn drop(&mut self) {
        wsl_tmux(&self.0, &["kill-server"]);
    }
}

#[test]
fn latencia_pool_frente_a_wsl_exe() {
    if !cfg!(feature = "test-hooks") || std::env::var("AGM_HELPER_BIN").is_err() {
        eprintln!("sin --features test-hooks o sin AGM_HELPER_BIN: se omite (nunca se usa el helper instalado del usuario)");
        return;
    }
    let srv = Srv(format!("agm-d71-win-{}", std::process::id()));
    assert!(
        wsl_tmux(
            &srv.0,
            &[
                "-f",
                "/dev/null",
                "new-session",
                "-d",
                "-s",
                "hist",
                "-x",
                "120",
                "-y",
                "40",
                "bash",
                "-c",
                "seq 1 2000; exec sleep 600"
            ]
        ),
        "tmux en WSL"
    );
    std::thread::sleep(Duration::from_millis(500));

    let pool = HelperPool::wsl();
    let fast = ScrollRoute::wsl(
        pool.clone(),
        &distro(),
        &srv.0,
        Box::new(|s: &str| panic!("no debe degradarse: {s}")),
    );
    let t = Instant::now();
    let q = fast
        .run("hist", TmuxOp::Query)
        .expect("query por el helper");
    let first_ms = t.elapsed().as_secs_f64() * 1000.0;
    assert!(q.has_bar() && q.history >= 1900, "{q:?}");
    assert!(!fast.degraded());
    let (mut fq, mut fg) = (vec![], vec![]);
    for i in 0..40u32 {
        let t = Instant::now();
        fast.run("hist", TmuxOp::Query).expect("query");
        fq.push(t.elapsed().as_secs_f64() * 1000.0);
        let t = Instant::now();
        let g = fast
            .run("hist", TmuxOp::Goto { n: 10 + i * 37 })
            .expect("goto");
        fg.push(t.elapsed().as_secs_f64() * 1000.0);
        assert_eq!(g.pos, 10 + i * 37);
    }
    assert!(!fast.run("hist", TmuxOp::Cancel).unwrap().in_mode);

    // Degradado: el mismo canal SIN helper (solo `wsl.exe`).
    let notices = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let n2 = notices.clone();
    let slow = ScrollRoute::new(
        &srv.0,
        None,
        {
            let d = distro();
            Box::new(move |args: &[String]| {
                Command::new("wsl.exe")
                    .args(["-d", &d, "--exec", "tmux"])
                    .args(args)
                    .output()
                    .ok()
                    .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            })
        },
        Box::new(move |_| {
            n2.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }),
    );
    let (mut sq, mut sg) = (vec![], vec![]);
    for i in 0..8u32 {
        let t = Instant::now();
        slow.run("hist", TmuxOp::Query).expect("query degradada");
        sq.push(t.elapsed().as_secs_f64() * 1000.0);
        let t = Instant::now();
        assert_eq!(
            slow.run("hist", TmuxOp::Goto { n: 100 + i })
                .expect("goto degradado")
                .pos,
            100 + i
        );
        sg.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    slow.run("hist", TmuxOp::Cancel);
    assert_eq!(
        notices.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "aviso único"
    );
    let (fq50, fq95, fg50, fg95) = (
        pct(&mut fq, 50.),
        pct(&mut fq, 95.),
        pct(&mut fg, 50.),
        pct(&mut fg, 95.),
    );
    let (sq50, sg50) = (pct(&mut sq, 50.), pct(&mut sg, 50.));
    println!(
        "{{\"story\":71,\"distro\":\"{}\",\"helper_first_ms\":{first_ms:.1},\"helper_query_p50\":{fq50:.2},\"helper_query_p95\":{fq95:.2},\"helper_goto_p50\":{fg50:.2},\"helper_goto_p95\":{fg95:.2},\"n_helper\":40,\"wsl_query_p50\":{sq50:.1},\"wsl_goto_p50\":{sg50:.1},\"n_wsl\":8,\"spawned\":{}}}",
        distro(),
        pool.spawned()
    );
    assert!(fq50 < 100.0 && fg50 < 100.0, "camino rápido ≪ 100 ms");
    assert_eq!(pool.spawned(), 1);
}
