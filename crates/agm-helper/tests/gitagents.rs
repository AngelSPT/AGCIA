//! Story 27: `GitStatus` y `AgentsList` con el binario real. `XDG_RUNTIME_DIR` propio en cada helper (nunca el
//! `hook.sock` real) y `HOME` propio donde importa; los `git`/`claude` simulados viven en carpetas temporales.
use agm_proto::*;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_agm-helper");

struct H {
    child: Child,
    w: ChildStdin,
    rx: Receiver<Frame>,
    features: Vec<String>,
    _xdg: tempfile::TempDir,
}
impl Drop for H {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
/// `path` = PATH del helper (None = el del entorno); `home` = HOME del helper.
fn spawn(path: Option<&str>, home: Option<&Path>) -> H {
    spawn_in(path, home, None)
}
fn spawn_in(path: Option<&str>, home: Option<&Path>, cwd: Option<&Path>) -> H {
    let xdg = tempfile::tempdir().unwrap();
    let mut c = Command::new(BIN);
    c.arg("--stdio").env("XDG_RUNTIME_DIR", xdg.path()).env("AGM_NO_CLAUDE_VERSION", "1").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    if let Some(p) = path {
        c.env("PATH", p);
    }
    if let Some(d) = cwd {
        c.current_dir(d);
    }
    if let Some(h) = home {
        c.env("HOME", h);
    }
    let mut child = c.spawn().unwrap();
    let mut w = child.stdin.take().unwrap();
    let mut r = child.stdout.take().unwrap();
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        while let Ok(Some(f)) = Frame::read_from(&mut r) {
            if tx.send(f).is_err() {
                break;
            }
        }
    });
    Frame::json(HELLO, 0, &Hello { proto: 1, app: "t".into() }).write_to(&mut w).unwrap();
    let Msg::HelloOk(ok) = Msg::from_frame(&rx.recv_timeout(Duration::from_secs(5)).unwrap()) else { panic!("sin HelloOk") };
    H { child, w, rx, features: ok.features, _xdg: xdg }
}
impl H {
    fn git(&mut self, id: u32, root: &str) {
        Frame::json(GIT_STATUS, id, &GitStatusReq { root: root.into() }).write_to(&mut self.w).unwrap();
    }
    fn agents(&mut self, id: u32) {
        Frame::new(AGENTS_LIST, id, vec![]).write_to(&mut self.w).unwrap();
    }
    /// Espera la respuesta con ese id (GitInfo/AgentsData/Error).
    fn reply(&self, id: u32, max: Duration) -> Msg {
        let end = Instant::now() + max;
        loop {
            let f = self.rx.recv_timeout(end.saturating_duration_since(Instant::now())).unwrap_or_else(|_| panic!("sin respuesta a {id}"));
            match Msg::from_frame(&f) {
                m @ (Msg::GitInfo { id: i, .. } | Msg::AgentsData { id: i, .. } | Msg::Error { id: i, .. }) if i == id => return m,
                _ => {}
            }
        }
    }
    fn git_info(&mut self, id: u32, root: &str) -> GitInfo {
        self.git(id, root);
        match self.reply(id, Duration::from_secs(10)) {
            Msg::GitInfo { info, .. } => info,
            m => panic!("{m:?}"),
        }
    }
}

fn git(dir: &Path, args: &[&str]) {
    let o = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false", "-c", "init.defaultBranch=main"])
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
}
fn script(dir: &Path, name: &str, body: &str) {
    let p = dir.join(name);
    std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
}
fn sys_path(extra: &Path) -> String {
    format!("{}:/usr/bin:/bin", extra.display())
}

#[test]
fn declara_features_git_y_agents() {
    let h = spawn(None, None);
    assert!(h.features.iter().any(|f| f == "git") && h.features.iter().any(|f| f == "agents"), "{:?}", h.features);
}

#[test]
fn repo_con_staged_modificados_sin_seguimiento_y_ahead_behind() {
    let t = tempfile::tempdir().unwrap();
    let (remote, a, b) = (t.path().join("remote.git"), t.path().join("a"), t.path().join("b"));
    git(t.path(), &["init", "-q", "--bare", remote.to_str().unwrap()]);
    git(t.path(), &["clone", "-q", remote.to_str().unwrap(), a.to_str().unwrap()]);
    std::fs::write(a.join("base.txt"), "1").unwrap();
    std::fs::write(a.join("mod.txt"), "1").unwrap();
    std::fs::write(a.join("mod2.txt"), "1").unwrap();
    git(&a, &["add", "."]);
    git(&a, &["commit", "-q", "-m", "base"]);
    git(&a, &["push", "-q", "origin", "HEAD:main"]);
    git(&a, &["branch", "-q", "--set-upstream-to=origin/main"]);
    git(t.path(), &["clone", "-q", remote.to_str().unwrap(), b.to_str().unwrap()]);
    std::fs::write(b.join("otro.txt"), "x").unwrap();
    git(&b, &["add", "."]);
    git(&b, &["commit", "-q", "-m", "otro"]);
    git(&b, &["push", "-q", "origin", "HEAD:main"]);
    // a: 2 commits locales (ahead 2) y 1 remoto sin traer (behind 1, tras fetch)
    for n in 0..2 {
        std::fs::write(a.join(format!("l{n}.txt")), "x").unwrap();
        git(&a, &["add", "."]);
        git(&a, &["commit", "-q", "-m", "local"]);
    }
    git(&a, &["fetch", "-q"]);
    // 1 staged (nuevo), 1 staged+modificado, 2 modificados, 3 sin seguimiento
    std::fs::write(a.join("staged.txt"), "s").unwrap();
    git(&a, &["add", "staged.txt"]);
    std::fs::write(a.join("mod.txt"), "2").unwrap();
    git(&a, &["add", "mod.txt"]);
    std::fs::write(a.join("mod.txt"), "3").unwrap();
    std::fs::write(a.join("mod2.txt"), "2").unwrap();
    for n in 0..3 {
        std::fs::write(a.join(format!("nuevo{n}.txt")), "u").unwrap();
    }
    let mut h = spawn(None, None);
    let i = h.git_info(1, a.to_str().unwrap());
    assert_eq!((i.branch.as_str(), i.upstream.as_deref(), i.ahead, i.behind), ("main", Some("origin/main"), 2, 1));
    assert_eq!((i.staged, i.modified, i.untracked, i.conflicted, i.total), (2, 2, 3, 0, 6), "{i:?}");
    assert!(!i.truncated && i.files.len() == 6);
    let f = |p: &str| i.files.iter().find(|f| f.p == p).unwrap_or_else(|| panic!("falta {p}: {:?}", i.files)).clone();
    assert_eq!((f("staged.txt").x.as_str(), f("staged.txt").y.as_str()), ("A", "."));
    assert_eq!((f("mod.txt").x.as_str(), f("mod.txt").y.as_str()), ("M", "M"));
    assert_eq!((f("mod2.txt").x.as_str(), f("mod2.txt").y.as_str()), (".", "M"));
    assert_eq!(f("nuevo0.txt").x, "?");
    // `git status` no escribe el índice (GIT_OPTIONAL_LOCKS=0): sin index.lock tras la consulta
    assert!(!a.join(".git/index.lock").exists());
}

#[test]
fn repo_con_5000_cambios_devuelve_2000_rutas_y_truncado() {
    let t = tempfile::tempdir().unwrap();
    git(t.path(), &["init", "-q"]);
    for n in 0..5000 {
        std::fs::write(t.path().join(format!("f{n:04}.txt")), "x").unwrap();
    }
    let mut h = spawn(None, None);
    let t0 = Instant::now();
    let i = h.git_info(1, t.path().to_str().unwrap());
    assert_eq!((i.files.len(), i.untracked, i.total, i.truncated), (2000, 5000, 5000, true));
    assert!(t0.elapsed() < Duration::from_secs(2), "{:?}", t0.elapsed());
    // y la trama completa cabe (payload razonable)
    assert!(Frame::json(GIT_INFO, 1, &i).payload.len() < 1 << 20);
}

#[test]
fn carpeta_que_no_es_repo_responde_norepo() {
    let t = tempfile::tempdir().unwrap();
    let mut h = spawn(None, None);
    h.git(1, t.path().to_str().unwrap());
    assert!(matches!(h.reply(1, Duration::from_secs(5)), Msg::Error { code: Some(c), .. } if c == "norepo"));
}

#[test]
fn git_colgado_responde_error_a_los_2s_y_el_helper_sigue_atendiendo() {
    let t = tempfile::tempdir().unwrap();
    let bin = t.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    script(&bin, "git", "exec sleep 30"); // exec: el pid de git es el del sleep
    let mut h = spawn(Some(&sys_path(&bin)), None);
    let work = t.path().join("w");
    std::fs::create_dir(&work).unwrap();
    let t0 = Instant::now();
    h.git(1, work.to_str().unwrap());
    // mientras git cuelga, el helper atiende otras peticiones (ListTree)
    std::fs::write(work.join("f"), "x").unwrap();
    Frame::json(LIST_TREE, 2, &ListTreeReq { path: work.to_str().unwrap().into(), hidden: true, batch: 100 }).write_to(&mut h.w).unwrap();
    let mut listed_at = None;
    let end = Instant::now() + Duration::from_secs(6);
    let err = loop {
        let f = h.rx.recv_timeout(end.saturating_duration_since(Instant::now())).expect("sin Error de git");
        match Msg::from_frame(&f) {
            Msg::TreeDone { id: 2, .. } => listed_at = Some(t0.elapsed()),
            Msg::Error { id: 1, code, message } => break (code, message, t0.elapsed()),
            _ => {}
        }
    };
    assert_eq!(err.0.as_deref(), Some("timeout"), "{}", err.1);
    assert!(err.2 >= Duration::from_millis(1900) && err.2 < Duration::from_millis(3000), "tardó {:?}", err.2);
    assert!(listed_at.is_some_and(|l| l < Duration::from_millis(1500)), "el helper no atendió durante el cuelgue: {listed_at:?}");
    // sigue vivo y responde a otra consulta
    h.git(3, work.to_str().unwrap());
    assert!(matches!(h.reply(3, Duration::from_secs(4)), Msg::Error { code: Some(c), .. } if c == "timeout"));
    // sin ningún git: nogit
    let vacio = t.path().join("vacio");
    std::fs::create_dir(&vacio).unwrap();
    let mut h2 = spawn(Some(vacio.to_str().unwrap()), None);
    h2.git(1, work.to_str().unwrap());
    assert!(matches!(h2.reply(1, Duration::from_secs(5)), Msg::Error { code: Some(c), .. } if c == "nogit"));
}

#[test]
fn git_que_no_sale_con_exec_tambien_se_corta_a_los_2s() {
    let t = tempfile::tempdir().unwrap();
    let bin = t.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    script(&bin, "git", "sleep 20; echo tarde"); // el nieto `sleep` retiene la tubería
    let mut h = spawn(Some(&sys_path(&bin)), None);
    let t0 = Instant::now();
    h.git(1, t.path().to_str().unwrap());
    assert!(matches!(h.reply(1, Duration::from_secs(6)), Msg::Error { code: Some(c), .. } if c == "timeout"));
    assert!(t0.elapsed() < Duration::from_millis(3000), "{:?}", t0.elapsed());
}

#[test]
fn raices_hostiles_no_ejecutan_nada_y_se_consultan_bien() {
    let t = tempfile::tempdir().unwrap();
    let sent = t.path().join("sent");
    std::fs::create_dir(&sent).unwrap();
    let mut h = spawn_in(None, None, Some(&sent));
    // carpetas reales con nombres hostiles que SON repos
    let nombres = ["c$(touch pwn1) d", "bt`touch pwn2`x", "x;touch pwn6;y", "home$HOME", "semi;colon;", "sp ace", "salto\nlinea", "q\"uo'te", "-guion", "amp&x|y"];
    for (n, nombre) in nombres.iter().enumerate() {
        let d = t.path().join(nombre);
        std::fs::create_dir(&d).unwrap();
        git(&d, &["init", "-q"]);
        std::fs::write(d.join("a.txt"), "x").unwrap();
        let i = h.git_info(n as u32 + 1, d.to_str().unwrap());
        assert_eq!((i.untracked, i.total), (1, 1), "{nombre:?}: {i:?}");
    }
    // rutas hostiles que NO existen o no son absolutas: error `noroot`, nunca ejecución
    let malas = [format!("/tmp/x; touch {}/pwn3", sent.display()), format!("$(touch {}/pwn4)", sent.display()), "relativa".to_string(), "-C".to_string(), String::new(), "/etc/passwd".to_string(), format!("/tmp/`touch {}/pwn5`", sent.display())];
    for (n, r) in malas.iter().enumerate() {
        let id = 100 + n as u32;
        h.git(id, r);
        assert!(matches!(h.reply(id, Duration::from_secs(5)), Msg::Error { code: Some(c), .. } if c == "noroot"), "{r:?}");
    }
    assert_eq!(std::fs::read_dir(&sent).unwrap().count(), 0, "se creó un fichero centinela: hubo ejecución");
    // y tampoco dentro de los propios repos (cwd de git)
    for e in std::fs::read_dir(t.path()).unwrap().flatten().filter(|e| e.path().is_dir()) {
        assert!(std::fs::read_dir(e.path()).unwrap().flatten().all(|f| !f.file_name().to_string_lossy().starts_with("pwn")), "centinela en {:?}", e.path());
    }
}

#[test]
fn agents_devuelve_el_stdout_crudo_y_degrada_con_error() {
    let t = tempfile::tempdir().unwrap();
    let bin = t.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    let home = t.path().join("home");
    std::fs::create_dir(&home).unwrap();
    // claude simulado: comprueba los argumentos exactos
    script(&bin, "claude", "[ \"$1 $2\" = \"agents --json\" ] || exit 9\nprintf '[{\"cwd\":\"/x\",\"kind\":\"interactive\",\"status\":\"idle\"}]\\n'");
    let mut h = spawn(Some(&sys_path(&bin)), Some(&home));
    h.agents(1);
    assert_eq!(h.reply(1, Duration::from_secs(5)), Msg::AgentsData { id: 1, raw: b"[{\"cwd\":\"/x\",\"kind\":\"interactive\",\"status\":\"idle\"}]\n".to_vec() });
    // sale con error
    script(&bin, "claude", "echo 'no config' >&2; exit 3");
    h.agents(2);
    assert!(matches!(h.reply(2, Duration::from_secs(5)), Msg::Error { code: Some(c), message, .. } if c == "failed" && message.contains("no config")));
    // salida vacía
    script(&bin, "claude", "exit 0");
    h.agents(3);
    assert!(matches!(h.reply(3, Duration::from_secs(5)), Msg::Error { code: Some(c), .. } if c == "failed"));
    // comando inexistente (ni en PATH ni en ~/.local/bin): 0x8F noclaude, el helper sigue vivo
    let vacio = t.path().join("vacio");
    std::fs::create_dir(&vacio).unwrap();
    let mut h2 = spawn(Some(vacio.to_str().unwrap()), Some(&home));
    h2.agents(1);
    assert!(matches!(h2.reply(1, Duration::from_secs(5)), Msg::Error { code: Some(c), .. } if c == "noclaude"));
    h2.git(2, t.path().to_str().unwrap());
    assert!(matches!(h2.reply(2, Duration::from_secs(5)), Msg::Error { id: 2, .. }));
    // `~/.local/bin/claude` se usa si no está en el PATH
    std::fs::create_dir_all(home.join(".local/bin")).unwrap();
    script(&home.join(".local/bin"), "claude", "echo '[]'");
    h2.agents(3);
    assert_eq!(h2.reply(3, Duration::from_secs(5)), Msg::AgentsData { id: 3, raw: b"[]\n".to_vec() });
}

#[test]
fn json_invalido_en_git_status_es_error_no_cuelgue() {
    let mut h = spawn(None, None);
    Frame::new(GIT_STATUS, 1, b"no json".to_vec()).write_to(&mut h.w).unwrap();
    assert!(matches!(h.reply(1, Duration::from_secs(3)), Msg::Error { id: 1, .. }));
    let _: PathBuf = PathBuf::new();
    let _ = h.w.flush();
}
