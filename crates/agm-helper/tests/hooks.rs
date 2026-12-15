//! Story 26: receptor de hooks, cliente `agm-helper hook` e instalador, con el binario real y fixtures de Claude 2.1.329.
//! Todo con `XDG_RUNTIME_DIR`/`HOME` propios en carpetas temporales: ni el socket ni `~/.claude` reales se tocan (R10).
use agm_proto::*;
use std::io::Write;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_agm-helper");
const FIX: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../agm-core/tests/fixtures/hooks"
);

fn fixture(name: &str) -> String {
    std::fs::read_to_string(format!("{FIX}/{name}"))
        .unwrap_or_else(|e| panic!("fixture {name}: {e}"))
}

struct Helper {
    child: Child,
    w: ChildStdin,
    rx: Receiver<Frame>,
    xdg: std::path::PathBuf,
    features: Vec<String>,
}
impl Drop for Helper {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
fn spawn_helper(xdg: &std::path::Path) -> Helper {
    let mut child = Command::new(BIN)
        .arg("--stdio")
        .env("XDG_RUNTIME_DIR", xdg)
        .env("AGM_NO_CLAUDE_VERSION", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut w = child.stdin.take().unwrap();
    let mut r: ChildStdout = child.stdout.take().unwrap();
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        while let Ok(Some(f)) = Frame::read_from(&mut r) {
            if tx.send(f).is_err() {
                break;
            }
        }
    });
    Frame::json(
        HELLO,
        0,
        &Hello {
            proto: 1,
            app: "test".into(),
        },
    )
    .write_to(&mut w)
    .unwrap();
    let f = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let Msg::HelloOk(ok) = Msg::from_frame(&f) else {
        panic!("sin HelloOk")
    };
    Helper {
        child,
        w,
        rx,
        xdg: xdg.to_path_buf(),
        features: ok.features,
    }
}
impl Helper {
    fn next_event(&self) -> HookEvent {
        loop {
            let f = self
                .rx
                .recv_timeout(Duration::from_secs(5))
                .expect("sin HookEvent");
            if let Msg::HookEvent(e) = Msg::from_frame(&f) {
                return e;
            }
        }
    }
    fn decide(&mut self, seq: u64, decision: Decision, reason: Option<&str>) {
        Frame::json(
            HOOK_DECISION,
            0,
            &HookDecision {
                seq,
                decision,
                reason: reason.map(Into::into),
            },
        )
        .write_to(&mut self.w)
        .unwrap();
    }
    /// Lanza `agm-helper hook <evento>` con `stdin` y devuelve el hijo (stdout capturado).
    fn hook(&self, event: &str, stdin: &str, wait_ms: Option<u64>) -> Child {
        spawn_hook(&self.xdg, event, stdin, wait_ms)
    }
}
fn spawn_hook(xdg: &std::path::Path, event: &str, stdin: &str, wait_ms: Option<u64>) -> Child {
    let mut c = Command::new(BIN);
    c.args(["hook", event])
        .env("XDG_RUNTIME_DIR", xdg)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(w) = wait_ms {
        c.env("AGM_HOOK_WAIT_MS", w.to_string());
    }
    let mut ch = c.spawn().unwrap();
    let mut si = ch.stdin.take().unwrap();
    let _ = si.write_all(stdin.as_bytes()); // si el hook ya salió (app cerrada), el pipe puede estar roto
    drop(si);
    ch
}
fn tmp() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}
fn out_of(c: Child) -> (bool, String, Duration) {
    let t = Instant::now();
    let o = c.wait_with_output().unwrap();
    (
        o.status.success(),
        String::from_utf8_lossy(&o.stdout).into_owned(),
        t.elapsed(),
    )
}
fn json(s: &str) -> serde_json::Value {
    serde_json::from_str(s).unwrap()
}

#[test]
fn hello_declara_hooks_y_socket_con_permisos() {
    use std::os::unix::fs::PermissionsExt;
    let d = tmp();
    let h = spawn_helper(d.path());
    assert!(
        h.features.iter().any(|f| f == FEATURE_HOOKS)
            && h.features.iter().any(|f| f == FEATURE_READ_FILE),
        "{:?}",
        h.features
    );
    let mode = |p: &str| {
        std::fs::metadata(d.path().join(p))
            .unwrap()
            .permissions()
            .mode()
            & 0o777
    };
    assert_eq!(mode("agm"), 0o700);
    assert_eq!(mode("agm/hook.sock"), 0o600);
}

#[test]
fn evento_con_campos_desconocidos_llega_con_raw_integro() {
    let d = tmp();
    let h = spawn_helper(d.path());
    let mut raw = json(&fixture("Notification.json"));
    raw["campo_futuro"] = serde_json::json!({"x": [1, 2, {"y": null}], "z": "ñ"});
    let c = h.hook("Notification", &raw.to_string(), None);
    let (ok, out, _) = out_of(c);
    assert!(ok && out.is_empty());
    let ev = h.next_event();
    assert_eq!(ev.event, "Notification");
    assert_eq!(ev.seq, 1);
    assert_eq!(ev.cwd, "/tmp/spike18/proj");
    assert_eq!(
        ev.raw, raw,
        "raw debe ser íntegro, también con campos desconocidos"
    );
    assert!(ev.transcript.unwrap().ends_with(".jsonl"));
}

#[test]
fn todos_los_fixtures_reales_se_entregan() {
    let d = tmp();
    let h = spawn_helper(d.path());
    let mut n = 0;
    for e in std::fs::read_dir(FIX).unwrap().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with("out.")
            || !name.ends_with(".json")
            || name.starts_with("PermissionRequest")
        {
            continue;
        }
        let event = name.split('.').next().unwrap().to_string();
        let raw = json(&fixture(&name));
        let (ok, out, _) = out_of(h.hook(&event, &raw.to_string(), None));
        assert!(ok && out.is_empty(), "{name}");
        let ev = h.next_event();
        assert_eq!(
            (ev.event.as_str(), &ev.raw),
            (event.as_str(), &raw),
            "{name}"
        );
        n += 1;
    }
    assert!(n >= 5, "pocos fixtures: {n}");
}

fn permission_case(decision: Decision, reason: Option<&str>, expected_fixture: Option<&str>) {
    let d = tmp();
    let mut h = spawn_helper(d.path());
    let c = h.hook(
        "PermissionRequest",
        &fixture("PermissionRequest.bash.json"),
        None,
    );
    let ev = h.next_event();
    assert_eq!(ev.event, "PermissionRequest");
    h.decide(ev.seq, decision, reason);
    let (ok, out, dur) = out_of(c);
    assert!(ok);
    match expected_fixture {
        Some(f) => {
            let got = json(&out);
            let want = json(&fixture(f));
            if decision == Decision::Deny {
                // el fixture real usa su propio mensaje; el formato (claves) es lo que se contrasta
                assert_eq!(
                    got["hookSpecificOutput"]["decision"]["behavior"],
                    want["hookSpecificOutput"]["decision"]["behavior"]
                );
                assert_eq!(
                    got["hookSpecificOutput"]["decision"]["message"],
                    reason.unwrap()
                );
            } else {
                assert_eq!(got, want);
            }
        }
        None => assert!(out.is_empty(), "ask no debe imprimir: {out:?}"),
    }
    assert!(dur < Duration::from_secs(2), "{dur:?}");
}
#[test]
fn permission_allow_imprime_la_salida_real() {
    permission_case(Decision::Allow, None, Some("out.allow.json"));
}
#[test]
fn permission_deny_con_mensaje() {
    permission_case(
        Decision::Deny,
        Some("Denegado desde AGCIA"),
        Some("out.deny.json"),
    );
}
#[test]
fn permission_ask_no_imprime_nada() {
    permission_case(Decision::Ask, None, None);
}

#[test]
fn permission_sin_decision_sale_0_sin_salida_al_expirar() {
    let d = tmp();
    let h = spawn_helper(d.path());
    let c = h.hook(
        "PermissionRequest",
        &fixture("PermissionRequest.write.json"),
        Some(700),
    );
    h.next_event();
    let (ok, out, dur) = out_of(c);
    assert!(ok && out.is_empty());
    assert!(
        dur >= Duration::from_millis(650) && dur < Duration::from_secs(3),
        "{dur:?}"
    );
}

/// Criterio literal de la story: a los 55 s (valor por defecto, sin override) sale 0 sin salida. Tarda ~55 s.
#[test]
#[ignore = "tarda 55 s; se ejecuta con --include-ignored (story 26)"]
fn permission_sin_decision_a_los_55_s_real() {
    let d = tmp();
    let h = spawn_helper(d.path());
    let c = h.hook(
        "PermissionRequest",
        &fixture("PermissionRequest.bash.json"),
        None,
    );
    h.next_event();
    let (ok, out, dur) = out_of(c);
    assert!(ok && out.is_empty());
    assert!(
        dur >= Duration::from_secs(54) && dur < Duration::from_secs(58),
        "{dur:?}"
    );
}

#[test]
fn decision_tardia_tras_salir_el_hook_no_tiene_efecto_y_el_helper_sigue_sano() {
    let d = tmp();
    let mut h = spawn_helper(d.path());
    let c = h.hook(
        "PermissionRequest",
        &fixture("PermissionRequest.bash.json"),
        Some(300),
    );
    let ev = h.next_event();
    let (ok, out, _) = out_of(c);
    assert!(ok && out.is_empty());
    h.decide(ev.seq, Decision::Allow, None); // llega tarde
    h.decide(9999, Decision::Deny, None); // seq inexistente
                                          // el helper sigue sirviendo: un hook nuevo recibe seq siguiente y su decisión se entrega
    let c2 = h.hook(
        "PermissionRequest",
        &fixture("PermissionRequest.write.json"),
        None,
    );
    let ev2 = h.next_event();
    assert_eq!(ev2.seq, ev.seq + 1);
    h.decide(ev2.seq, Decision::Deny, Some("x"));
    let (ok, out, _) = out_of(c2);
    assert!(ok && json(&out)["hookSpecificOutput"]["decision"]["behavior"] == "deny");
}

/// QA 18: respondiendo en el TUI el hook sigue vivo. Un `PostToolUse` posterior (sin `tool_use_id` en el permiso: se
/// correlaciona por sesión+herramienta+entrada) cierra la petición: el hook sale 0 sin salida, sin esperar 55 s,
/// y la decisión tardía de la app no hace nada.
#[test]
fn hook_vivo_tras_responder_en_el_tui_sale_al_llegar_post_tool_use() {
    let d = tmp();
    let mut h = spawn_helper(d.path());
    let perm = json(&fixture("PermissionRequest.bash.json"));
    let c = h.hook("PermissionRequest", &perm.to_string(), None);
    let ev = h.next_event();
    assert!(
        perm.get("tool_use_id").is_none(),
        "el fixture real no trae tool_use_id"
    );
    let mut post = serde_json::json!({"hook_event_name":"PostToolUse","tool_use_id":"toolu_1","tool_response":{"ok":true}});
    for k in ["session_id", "cwd", "tool_name", "tool_input"] {
        post[k] = perm[k].clone();
    }
    let t = Instant::now();
    let (ok, out, _) = out_of(h.hook("PostToolUse", &post.to_string(), None));
    assert!(ok && out.is_empty());
    h.next_event();
    let (ok, out, dur) = out_of(c);
    assert!(ok && out.is_empty(), "salida tardía del hook: sin efecto");
    assert!(t.elapsed() < Duration::from_secs(3) && dur < Duration::from_secs(3));
    h.decide(ev.seq, Decision::Allow, None);
    // nada colgado: otro permiso de la misma sesión funciona
    let c2 = h.hook("PermissionRequest", &perm.to_string(), None);
    let ev2 = h.next_event();
    h.decide(ev2.seq, Decision::Allow, None);
    assert!(json(&out_of(c2).1)["hookSpecificOutput"]["decision"]["behavior"] == "allow");
}

#[test]
fn app_cerrada_el_hook_sale_0_en_menos_de_100_ms() {
    let d = tmp(); // sin helper: ni siquiera existe el directorio del socket
    let stdin = fixture("PermissionRequest.bash.json");
    let mut tiempos = vec![];
    for ev in ["PermissionRequest", "Stop", "Notification", "PreToolUse"] {
        for _ in 0..5 {
            let t = Instant::now();
            let (ok, out, _) = out_of(spawn_hook(d.path(), ev, &stdin, None));
            tiempos.push(t.elapsed());
            assert!(ok && out.is_empty(), "{ev}");
        }
    }
    // socket obsoleto: fichero que ya no tiene a nadie escuchando
    std::fs::create_dir_all(d.path().join("agm")).unwrap();
    let l = std::os::unix::net::UnixListener::bind(d.path().join("agm/hook.sock")).unwrap();
    drop(l);
    for _ in 0..5 {
        let t = Instant::now();
        let (ok, out, _) = out_of(spawn_hook(d.path(), "PermissionRequest", &stdin, None));
        tiempos.push(t.elapsed());
        assert!(ok && out.is_empty());
    }
    tiempos.sort();
    let (max, mediana) = (*tiempos.last().unwrap(), tiempos[tiempos.len() / 2]);
    eprintln!(
        "app cerrada: mediana {mediana:?}, máx {max:?} ({} ejecuciones)",
        tiempos.len()
    );
    assert!(max < Duration::from_millis(100), "máx {max:?}");
}

#[test]
fn un_unico_receptor_por_socket_el_segundo_helper_avisa() {
    let d = tmp();
    let a = spawn_helper(d.path());
    let b = spawn_helper(d.path());
    assert!(a.features.iter().any(|f| f == FEATURE_HOOKS));
    assert!(
        !b.features.iter().any(|f| f == FEATURE_HOOKS),
        "el segundo no debe declarar hooks"
    );
    assert!(b.features.iter().any(|f| f == FEATURE_HOOKS_BUSY));
    // los eventos van al primero
    out_of(a.hook("Stop", &fixture("Stop.json"), None));
    assert_eq!(a.next_event().event, "Stop");
    assert!(b.rx.recv_timeout(Duration::from_millis(300)).is_err());
    // si el dueño muere, otro helper nuevo lo recupera (el lock es del proceso)
    drop(a);
    let c = spawn_helper(d.path());
    assert!(c.features.iter().any(|f| f == FEATURE_HOOKS));
}

#[test]
fn stdin_que_no_es_json_no_rompe_nada() {
    let d = tmp();
    let h = spawn_helper(d.path());
    for bad in ["", "no json", "{\"a\":", "\u{0}"] {
        let (ok, out, _) = out_of(h.hook("Stop", bad, None));
        assert!(ok && out.is_empty());
    }
    // nombre de evento no válido: sale 0 sin enviar nada
    let (ok, out, _) = out_of(h.hook("../Stop; touch x", "{}", None));
    assert!(ok && out.is_empty());
    out_of(h.hook("Stop", "{\"session_id\":\"s\"}", None));
    let ev = h.next_event();
    assert_eq!((ev.event.as_str(), ev.seq), ("Stop", 1));
}

#[test]
fn cwd_y_rutas_hostiles_viajan_literales_y_no_ejecutan_nada() {
    let d = tmp();
    let h = spawn_helper(d.path());
    let sent = d.path().join("pwn");
    std::fs::create_dir_all(&sent).unwrap();
    let s = sent.to_string_lossy();
    let nombres = [
        format!("/tmp/c$(touch {s}/pwn1) d"),
        format!("/tmp/bt`touch {s}/pwn2`x"),
        format!("/tmp/dq\"$(touch {s}/pwn3)\"x y"),
        "/tmp/home$HOME".into(),
        "/tmp/q\"uo\\back".into(),
        "/tmp/trail\\".into(),
        "/tmp/s'q;semi|pipe&amp#ha".into(),
        "/tmp/ñandú 日本\u{1F600}".into(),
        "/tmp/-guion\nsalto\tTab".into(),
        "relativa/../x".into(),
    ];
    for cwd in nombres {
        let raw = serde_json::json!({"session_id":"s","cwd":cwd,"transcript_path":format!("{cwd}/t.jsonl"),"hook_event_name":"Notification","message":cwd});
        let (ok, out, _) = out_of(h.hook("Notification", &raw.to_string(), None));
        assert!(ok && out.is_empty());
        let ev = h.next_event();
        assert_eq!(ev.cwd, cwd);
        assert_eq!(ev.raw, raw);
    }
    assert_eq!(
        std::fs::read_dir(&sent).unwrap().count(),
        0,
        "no debe ejecutarse nada de las rutas"
    );
}

#[test]
fn instalador_cli_sobre_home_de_prueba() {
    let d = tmp();
    let cfg = d.path().join(".claude");
    std::fs::create_dir_all(&cfg).unwrap();
    let st = cfg.join("settings.json");
    let orig = r#"{"theme":"dark","statusLine":{"type":"command","command":"x"},"hooks":{"Stop":[{"hooks":[{"type":"command","command":"/usr/bin/mio"}]}]}}"#;
    std::fs::write(&st, orig).unwrap();
    let run = |cmd: &str, extra: &[&str]| {
        Command::new(BIN)
            .arg(cmd)
            .args(extra)
            .env("HOME", d.path())
            .env_remove("CLAUDE_CONFIG_DIR")
            .output()
            .unwrap()
    };
    // por defecto: $HOME/.claude/settings.json (HOME de prueba)
    let o = run("install-hooks", &[]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let once = std::fs::read(&st).unwrap();
    assert!(cfg.join("settings.json.agm-bak").exists());
    let o = run("install-hooks", &[]);
    assert!(String::from_utf8_lossy(&o.stdout).contains("sin cambios"));
    assert_eq!(std::fs::read(&st).unwrap(), once);
    let v = json(&String::from_utf8(once).unwrap());
    assert_eq!(v["hooks"]["Stop"].as_array().unwrap().len(), 2);
    assert!(v["hooks"]["PermissionRequest"][0]["hooks"][0]["command"]
        .as_str()
        .unwrap()
        .contains(BIN));
    assert!(run("uninstall-hooks", &[]).status.success());
    assert_eq!(std::fs::read_to_string(&st).unwrap(), orig);
    // CLAUDE_CONFIG_DIR manda sobre HOME
    let other = d.path().join("otro");
    let o = Command::new(BIN)
        .arg("install-hooks")
        .env("HOME", d.path())
        .env("CLAUDE_CONFIG_DIR", &other)
        .output()
        .unwrap();
    assert!(o.status.success() && other.join("settings.json").exists());
    // hostil: falla con código != 0, mensaje en stderr y original intacto
    std::fs::write(&st, "{\"hooks\": 3}").unwrap();
    let o = run("install-hooks", &[]);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("`hooks` debe ser un objeto"));
    assert_eq!(std::fs::read_to_string(&st).unwrap(), "{\"hooks\": 3}");
}

#[test]
fn instalador_cli_codex_gemini_y_antigravity_sobre_home_de_prueba() {
    let d = tmp();
    let claude_dir = d.path().join(".claude");
    let gemini_dir = d.path().join(".gemini");
    let codex_dir = d.path().join(".codex");
    std::fs::create_dir_all(&claude_dir).unwrap();

    let run = |cmd: &str, extra: &[&str]| {
        Command::new(BIN)
            .arg(cmd)
            .args(extra)
            .env("HOME", d.path())
            .env_remove("CLAUDE_CONFIG_DIR")
            .output()
            .unwrap()
    };

    // 1) Proveedores ausentes: sin error e informa "no instalado" para Gemini, Codex y OpenCode.
    std::fs::write(claude_dir.join("settings.json"), "{}").unwrap();
    let o = run("install-hooks", &[]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let out = String::from_utf8_lossy(&o.stdout);
    assert!(out.contains("no instalado: gemini"), "{out}");
    assert!(out.contains("no instalado: codex"), "{out}");
    assert!(out.contains("no instalado: opencode"), "{out}");
    assert!(
        !gemini_dir.exists() && !codex_dir.exists() && !d.path().join(".config/opencode").exists()
    );

    // 2) Solo Antigravity presente (`~/.gemini/config/hooks.json`): Gemini CLI sigue sin instalarse ni crear settings.json.
    std::fs::create_dir_all(gemini_dir.join("config")).unwrap();
    std::fs::write(gemini_dir.join("config/hooks.json"), "{}").unwrap();
    let o = run("install-hooks", &[]);
    assert!(o.status.success());
    let out = String::from_utf8_lossy(&o.stdout);
    assert!(out.contains("no instalado: gemini"), "{out}");
    assert!(!gemini_dir.join("settings.json").exists());
    assert!(gemini_dir.join("config/hooks.json").exists());

    // 3) Todos presentes: `.agm-bak`, claves propias, idempotencia y desinstalación restaurada.
    let gem_orig = r#"{"selectedAuthType":"oauth-personal","hooks":{"BeforeTool":[{"hooks":[{"type":"command","command":"/bin/true"}]}]}}"#;
    let codex_orig = "model = \"gpt-5\"\n\n[features]\nshell_tool = true\n";
    let agy_orig = "{\"mio\":{}}\n";
    std::fs::write(gemini_dir.join("settings.json"), gem_orig).unwrap();
    std::fs::write(gemini_dir.join("config/hooks.json"), agy_orig).unwrap();
    std::fs::create_dir_all(&codex_dir).unwrap();
    std::fs::write(codex_dir.join("config.toml"), codex_orig).unwrap();

    let o = run("install-hooks", &[]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(gemini_dir.join("settings.json.agm-bak").exists());
    assert!(gemini_dir.join("config/hooks.json.agm-bak").exists());
    assert!(codex_dir.join("config.toml.agm-bak").exists());

    let g1 = std::fs::read(gemini_dir.join("settings.json")).unwrap();
    let a1 = std::fs::read(gemini_dir.join("config/hooks.json")).unwrap();
    let c1 = std::fs::read(codex_dir.join("config.toml")).unwrap();

    let gv = json(&String::from_utf8(g1.clone()).unwrap());
    assert_eq!(gv["selectedAuthType"], "oauth-personal");
    assert_eq!(gv["hooks"]["BeforeTool"].as_array().unwrap().len(), 2);
    assert!(gv["hooks"]["AfterAgent"][0]["hooks"][0]["command"]
        .as_str()
        .unwrap()
        .contains("hook --agent gemini AfterAgent"));
    let cs = String::from_utf8(c1.clone()).unwrap();
    assert!(
        cs.contains("hook\", \"--agent\", \"codex\", \"notify\""),
        "{cs}"
    );
    assert!(cs.contains("[features]"), "{cs}");

    // Segunda ejecución idempotente
    let o2 = run("install-hooks", &[]);
    assert!(o2.status.success());
    let out2 = String::from_utf8_lossy(&o2.stdout);
    assert!(
        out2.contains("sin cambios: ") && !out2.contains("actualizado:"),
        "{out2}"
    );
    assert_eq!(std::fs::read(gemini_dir.join("settings.json")).unwrap(), g1);
    assert_eq!(
        std::fs::read(gemini_dir.join("config/hooks.json")).unwrap(),
        a1
    );
    assert_eq!(std::fs::read(codex_dir.join("config.toml")).unwrap(), c1);

    // Desinstalación restaura los originales
    assert!(run("uninstall-hooks", &[]).status.success());
    assert_eq!(
        std::fs::read_to_string(gemini_dir.join("settings.json")).unwrap(),
        gem_orig
    );
    assert_eq!(
        std::fs::read_to_string(gemini_dir.join("config/hooks.json")).unwrap(),
        agy_orig
    );
    assert_eq!(
        std::fs::read_to_string(codex_dir.join("config.toml")).unwrap(),
        codex_orig
    );

    // 4) Ilegibles / notify ajeno: omitidos con aviso y sin tocar los ficheros.
    std::fs::write(gemini_dir.join("settings.json"), "{corrupto").unwrap();
    let _ = std::fs::remove_file(gemini_dir.join("settings.json.agm-bak"));
    let codex_custom = "notify = [\"notify-send\", \"codex\"]\n";
    std::fs::write(codex_dir.join("config.toml"), codex_custom).unwrap();
    let _ = std::fs::remove_file(codex_dir.join("config.toml.agm-bak"));

    let o3 = run("install-hooks", &[]);
    assert!(
        o3.status.success(),
        "{}",
        String::from_utf8_lossy(&o3.stderr)
    );
    let out3 = String::from_utf8_lossy(&o3.stdout);
    assert!(out3.contains("omitido: gemini"), "{out3}");
    assert!(out3.contains("omitido: codex"), "{out3}");
    assert_eq!(
        std::fs::read_to_string(gemini_dir.join("settings.json")).unwrap(),
        "{corrupto"
    );
    assert_eq!(
        std::fs::read_to_string(codex_dir.join("config.toml")).unwrap(),
        codex_custom
    );
    assert!(!gemini_dir.join("settings.json.agm-bak").exists());
    assert!(!codex_dir.join("config.toml.agm-bak").exists());

    // 5) `--settings <ruta>` explícito sin `--all` no toca otros proveedores.
    std::fs::write(gemini_dir.join("settings.json"), "{}").unwrap();
    std::fs::write(codex_dir.join("config.toml"), "model = \"o3\"\n").unwrap();
    let explicit = d.path().join("solo_claude.json");
    let o4 = run("install-hooks", &["--settings", explicit.to_str().unwrap()]);
    assert!(o4.status.success());
    assert!(explicit.exists());
    assert_eq!(
        std::fs::read_to_string(gemini_dir.join("settings.json")).unwrap(),
        "{}"
    );
    assert_eq!(
        std::fs::read_to_string(codex_dir.join("config.toml")).unwrap(),
        "model = \"o3\"\n"
    );
}

#[test]
fn instalador_cli_opencode_y_hook_opencode_no_bloqueante() {
    let d = tmp();
    let claude_dir = d.path().join(".claude");
    std::fs::create_dir_all(&claude_dir).unwrap();
    std::fs::write(claude_dir.join("settings.json"), "{}").unwrap();

    let run = |cmd: &str, extra: &[&str]| {
        Command::new(BIN)
            .arg(cmd)
            .args(extra)
            .env("HOME", d.path())
            .env_remove("CLAUDE_CONFIG_DIR")
            .output()
            .unwrap()
    };

    // Flag --opencode instala el plugin aunque ~/.config/opencode no existiera aún.
    let plugin = d.path().join(".config/opencode/plugins/agcia-hooks.js");
    let o = run("install-hooks", &["--opencode"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(plugin.is_file());
    let js = std::fs::read_to_string(&plugin).unwrap();
    assert!(js.starts_with("// agm-managed"));
    assert!(js.contains("session.created"));

    // Idempotente con --all cuando ~/.config/opencode existe.
    let o2 = run("install-hooks", &["--all"]);
    assert!(o2.status.success());
    let out2 = String::from_utf8_lossy(&o2.stdout);
    assert!(
        out2.contains("sin cambios:") && out2.contains("agcia-hooks.js"),
        "{out2}"
    );

    // Uninstall con --opencode elimina el plugin creado.
    let o3 = run("uninstall-hooks", &["--opencode"]);
    assert!(o3.status.success());
    assert!(!plugin.exists());

    // Cliente `agm-helper hook --agent opencode <event>`: siempre responde `{}` y nunca bloquea.
    let xdg = tmp();
    let h = spawn_helper(xdg.path());
    let mut c = Command::new(BIN)
        .args(["hook", "--agent", "opencode", "permission.asked"])
        .env("XDG_RUNTIME_DIR", xdg.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    c.stdin
        .take()
        .unwrap()
        .write_all(
            br#"{"type":"permission.asked","properties":{"sessionID":"ses-oc-1","directory":"/work/oc","permission":"bash"}}"#,
        )
        .unwrap();
    let (ok, out, dur) = out_of(c);
    assert!(ok && out.trim() == "{}" && dur < Duration::from_secs(2));
    let ev = h.next_event();
    assert_eq!(ev.agent.as_deref(), Some("opencode"));
    assert_eq!(ev.event, "permission.asked");
    assert_eq!(ev.session_id, "ses-oc-1");
    assert_eq!(ev.cwd, "/work/oc");
}
