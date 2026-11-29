//! Story 33: `WRITE_FILE` (0x0B) por stdio contra el helper real: feature en `HelloOk`, tramas mal formadas sin tumbar al
//! helper, códigos de error (`conflict|perm|io`), rutas hostiles literales (sin shell) y respuesta `WriteOk`.
use agm_proto::*;
use sha2::{Digest, Sha256};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

struct H {
    child: Child,
    w: ChildStdin,
    rx: Receiver<Frame>,
    xdg: std::path::PathBuf,
}
fn spawn() -> H {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let xdg = std::env::temp_dir().join(format!(
        "agm-write-xdg-{}-{}",
        std::process::id(),
        N.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
    ));
    std::fs::create_dir_all(&xdg).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_agm-helper"))
        .arg("--stdio")
        .env("XDG_RUNTIME_DIR", &xdg)
        .env("AGM_NO_CLAUDE_VERSION", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let w = child.stdin.take().unwrap();
    let mut r: ChildStdout = child.stdout.take().unwrap();
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        while let Ok(Some(f)) = Frame::read_from(&mut r) {
            if tx.send(f).is_err() {
                break;
            }
        }
    });
    H { child, w, rx, xdg }
}
impl Drop for H {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.xdg);
    }
}
fn sha(d: &[u8]) -> String {
    Sha256::digest(d)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
impl H {
    fn ask(&mut self, f: Frame) -> Msg {
        let id = f.id;
        f.write_to(&mut self.w).unwrap();
        loop {
            let r = Msg::from_frame(
                &self
                    .rx
                    .recv_timeout(Duration::from_secs(10))
                    .expect("el helper no respondió"),
            );
            match &r {
                Msg::WriteOk { id: i, .. } | Msg::Error { id: i, .. } if *i == id => return r,
                _ => {}
            }
        }
    }
    fn write(
        &mut self,
        id: u32,
        path: &str,
        expect: Option<&[u8]>,
        create: bool,
        data: &[u8],
    ) -> Result<WriteOk, (Option<String>, String)> {
        let req = WriteFileReq {
            path: path.into(),
            expect_sha256: expect.map(sha),
            create,
            eol_agnostic: true,
        };
        match self.ask(Frame::new(WRITE_FILE, id, encode_write_file(&req, data))) {
            Msg::WriteOk { ok, .. } => Ok(ok),
            Msg::Error { message, code, .. } => Err((code, message)),
            m => panic!("{m:?}"),
        }
    }
}

#[test]
fn hello_declara_write_file_y_escribe() {
    let mut h = spawn();
    Frame::json(
        HELLO,
        0,
        &Hello {
            proto: PROTO_VERSION,
            app: "t".into(),
        },
    )
    .write_to(&mut h.w)
    .unwrap();
    loop {
        if let Msg::HelloOk(ok) =
            Msg::from_frame(&h.rx.recv_timeout(Duration::from_secs(10)).unwrap())
        {
            assert!(
                ok.features.iter().any(|f| f == FEATURE_WRITE_FILE),
                "{:?}",
                ok.features
            );
            break;
        }
    }
    let d = tempfile::tempdir().unwrap();
    let f = d.path().join("a.txt");
    std::fs::write(&f, b"uno").unwrap();
    let ok = h
        .write(
            5,
            f.to_str().unwrap(),
            Some(b"uno"),
            false,
            b"dos\r\n\0\xff",
        )
        .unwrap();
    assert_eq!((ok.size, ok.sha256), (7, sha(b"dos\r\n\0\xff")));
    assert_eq!(std::fs::read(&f).unwrap(), b"dos\r\n\0\xff");
    // conflicto y permisos con su código estable
    let (code, _) = h
        .write(6, f.to_str().unwrap(), Some(b"otro"), false, b"x")
        .unwrap_err();
    assert_eq!(code.as_deref(), Some(CODE_CONFLICT));
    assert_eq!(std::fs::read(&f).unwrap(), b"dos\r\n\0\xff");
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o444)).unwrap();
    let (code, _) = h
        .write(7, f.to_str().unwrap(), Some(b"dos\r\n\0\xff"), false, b"x")
        .unwrap_err();
    assert_eq!(code.as_deref(), Some(CODE_PERM));
}

#[test]
fn tramas_mal_formadas_dan_error_io_y_el_helper_sigue_vivo() {
    let mut h = spawn();
    let d = tempfile::tempdir().unwrap();
    let f = d.path().join("a.txt");
    std::fs::write(&f, b"x").unwrap();
    for (i, bad) in [
        vec![],
        vec![1, 0],
        vec![255, 255, 255, 255, 9],
        vec![2, 0, 0, 0, b'{', b'x'],
        b"\x03\0\0\0{}\n".to_vec(),
    ]
    .into_iter()
    .enumerate()
    {
        match h.ask(Frame::new(WRITE_FILE, 10 + i as u32, bad)) {
            Msg::Error { code, .. } => assert_eq!(code.as_deref(), Some(CODE_IO), "caso {i}"),
            m => panic!("caso {i}: {m:?}"),
        }
    }
    // sigue vivo y escribe
    h.write(99, f.to_str().unwrap(), Some(b"x"), false, b"y")
        .unwrap();
    assert_eq!(std::fs::read(&f).unwrap(), b"y");
}

#[test]
fn rutas_hostiles_son_literales_y_no_ejecutan_nada() {
    let mut h = spawn();
    let d = tempfile::tempdir().unwrap();
    let sent = d.path().join("sentinelas");
    std::fs::create_dir(&sent).unwrap();
    let nombres = [
        format!("c$(touch {}/pwn1) d", sent.display()),
        format!("bt`touch {}/pwn2`x", sent.display()),
        "dq\"$(id)\"x y".to_string(),
        "home$HOME".into(),
        "semi;colon".into(),
        "pipe|x & y".into(),
        "-guion".into(),
        "salto\nlinea".into(),
        "ñandú\ttab 日本\u{1F600}".into(),
        "s'q".into(),
        "back\\slash".into(),
    ];
    for (i, n) in nombres.iter().enumerate() {
        let dir = d.path().join(n);
        std::fs::create_dir_all(&dir).unwrap();
        let leaf = n.replace('/', "_"); // algunos nombres llevan `/`: el último componente no puede
        let f = dir.join(&leaf);
        let p = f.to_str().unwrap();
        let ok = h
            .write(100 + i as u32, p, None, true, b"v1\r\n")
            .unwrap_or_else(|e| panic!("{n:?}: {e:?}"));
        assert_eq!(ok.sha256, sha(b"v1\r\n"));
        h.write(200 + i as u32, p, Some(b"v1\r\n"), false, b"v2")
            .unwrap_or_else(|e| panic!("{n:?}: {e:?}"));
        assert_eq!(std::fs::read(&f).unwrap(), b"v2", "{n:?}");
        // sin dejar temporales
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "{n:?}");
    }
    // rutas que parecen opciones, relativas o con trucos: error `io`, nada creado
    for (i, bad) in [
        "-C",
        "--version",
        "relativa.txt",
        "./x",
        "",
        "~/x",
        "$HOME/x",
    ]
    .iter()
    .enumerate()
    {
        let (code, _) = h.write(300 + i as u32, bad, None, true, b"x").unwrap_err();
        assert_eq!(code.as_deref(), Some(CODE_IO), "{bad:?}");
    }
    assert_eq!(
        std::fs::read_dir(&sent).unwrap().count(),
        0,
        "se creó un centinela"
    );
    // un directorio como destino no se toca
    let (code, _) = h
        .write(400, d.path().to_str().unwrap(), Some(b""), false, b"x")
        .unwrap_err();
    assert_eq!(code.as_deref(), Some(CODE_IO));
}
