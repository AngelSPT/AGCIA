use super::*;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

fn setup(dir: &Path, args: &[&str]) {
    let mut cmd = agm_git::proc::command("git");
    for name in UNSET {
        cmd.env_remove(name);
    }
    let out = cmd
        .current_dir(dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", dir.join("sin-config-global"))
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.autocrlf=false",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {out:?}");
}

fn local(path: &Path) -> Root {
    Root::Local {
        path: path.to_str().unwrap().into(),
    }
}

fn snapshot(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut todo = vec![root.to_owned()];
    while let Some(dir) = todo.pop() {
        for item in fs::read_dir(dir).unwrap() {
            let path = item.unwrap().path();
            if path.is_dir() {
                todo.push(path);
            } else {
                files.insert(path.clone(), fs::read(path).unwrap());
            }
        }
    }
    files
}

#[test]
fn separa_dos_proyectos_y_las_dos_versiones_sin_modificar_nada() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path();
    setup(repo, &["init", "-q"]);
    let a = repo.join("proyecto A");
    let b = repo.join("proyecto AB");
    fs::create_dir(&a).unwrap();
    fs::create_dir(&b).unwrap();
    for path in ["ambos", "preparado", "-disco", "borrado", "eliminado"] {
        fs::write(a.join(path), "base\n").unwrap();
    }
    fs::write(b.join("ambos"), "otro proyecto\n").unwrap();
    fs::write(repo.join(".gitignore"), "ignorado\n").unwrap();
    fs::write(repo.join(".gitattributes"), "ambos diff=custom\n").unwrap();
    setup(repo, &["add", "."]);
    setup(repo, &["commit", "-qm", "base"]);
    // Si se ejecutara algún controlador personalizado, fallaría la consulta.
    for key in [
        "diff.external",
        "diff.custom.command",
        "diff.custom.textconv",
    ] {
        setup(repo, &["config", key, "programa-inexistente"]);
    }
    fs::write(a.join("ambos"), "índice\n").unwrap();
    fs::write(a.join("preparado"), "en preparación\n").unwrap();
    fs::write(a.join("alta"), "agregado\n").unwrap();
    fs::remove_file(a.join("eliminado")).unwrap();
    setup(repo, &["add", "."]);
    fs::write(a.join("ambos"), "base\n").unwrap();
    fs::write(a.join("-disco"), "pendiente\n").unwrap();
    fs::remove_file(a.join("borrado")).unwrap();
    fs::create_dir(a.join("nuevo")).unwrap();
    fs::write(a.join("nuevo/ficha [1] λ"), "sin seguimiento\n").unwrap();
    fs::write(a.join("ignorado"), "ignorado\n").unwrap();
    fs::write(b.join("ambos"), "otro contenido\n").unwrap();
    let index = repo.join(".git/index");
    let mtime = fs::metadata(&index).unwrap().modified().unwrap();
    let before = snapshot(repo);

    let list = changes(&local(&a)).unwrap();
    assert!(!list.partial);
    let expected = [
        ("-disco", Mark::Modified, false, true, "+pendiente"),
        ("alta", Mark::Added, true, false, "+agregado"),
        ("ambos", Mark::Modified, true, true, "-base\n+índice"),
        ("borrado", Mark::Deleted, false, true, "-base"),
        ("eliminado", Mark::Deleted, true, false, "-base"),
        (
            "nuevo/ficha [1] λ",
            Mark::Untracked,
            false,
            false,
            "+sin seguimiento",
        ),
        ("preparado", Mark::Modified, true, false, "+en preparación"),
    ];
    assert_eq!(list.files.len(), expected.len(), "{list:?}");
    for (file, (name, mark, staged, unstaged, fragment)) in list.files.iter().zip(expected) {
        assert_eq!(file.path, name);
        assert_eq!(
            (file.mark, file.staged, file.unstaged),
            (mark, staged, unstaged)
        );
        let text = diff(&local(&a), file).unwrap();
        assert!(
            text.contains(fragment) && !text.contains("otro contenido"),
            "{text}"
        );
        if file.staged && file.unstaged {
            assert!(text.contains("-índice\n+base"), "{text}");
            assert!(
                text.contains("Preparados") && text.contains("Sin preparar"),
                "{text}"
            );
        }
    }
    let other = changes(&local(&b)).unwrap();
    assert_eq!(other.files.len(), 1);
    let text = diff(&local(&b), &other.files[0]).unwrap();
    assert!(text.contains("-otro proyecto\n+otro contenido"), "{text}");
    assert_eq!(fs::metadata(&index).unwrap().modified().unwrap(), mtime);
    assert_eq!(snapshot(repo), before);
}

#[test]
fn mover_entre_proyectos_solo_muestra_el_extremo_elegido() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path();
    let a = repo.join("A");
    let b = repo.join("B");
    fs::create_dir(&a).unwrap();
    fs::create_dir(&b).unwrap();
    setup(repo, &["init", "-q"]);
    fs::write(a.join("antes"), "contenido\n").unwrap();
    setup(repo, &["add", "."]);
    setup(repo, &["commit", "-qm", "base"]);
    fs::rename(a.join("antes"), b.join("después")).unwrap();
    setup(repo, &["add", "."]);
    for (dir, name, other, mark, line) in [
        (&a, "antes", "después", Mark::Deleted, "-contenido"),
        (&b, "después", "antes", Mark::Added, "+contenido"),
    ] {
        let list = changes(&local(dir)).unwrap();
        assert_eq!(list.files.len(), 1);
        let file = &list.files[0];
        assert_eq!(file.path, name);
        assert_eq!(file.mark, mark);
        let patch = diff(&local(dir), file).unwrap();
        assert!(patch.contains(line) && !patch.contains(other), "{patch}");
    }
}

#[test]
fn sin_head_binario_vacio_y_diff_parcial() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path();
    let root = local(repo);
    assert!(changes(&root).is_err());
    setup(repo, &["init", "-q"]);
    assert!(changes(&root).unwrap().files.is_empty());
    fs::write(repo.join("alta"), "primero\n").unwrap();
    setup(repo, &["add", "alta"]);
    fs::write(repo.join("bin"), b"\0secreto").unwrap();
    fs::write(repo.join("grande"), "abc\n".repeat(300_000)).unwrap();
    fs::write(repo.join("vacio"), "").unwrap();
    let list = changes(&root).unwrap();
    assert_eq!(list.files.len(), 4);
    let get = |n| diff(&root, &list.files[n]).unwrap();
    assert!(get(0).contains("+primero"));
    let binary = get(1);
    assert!(binary.contains("binario") && !binary.contains("secreto"));
    let large = get(2);
    assert!(large.contains("Diff parcial") && large.lines().count() < 20_010);
    assert!(get(3).contains("new file mode"));
    setup(repo, &["add", "vacio"]);
    assert!(diff(&root, &list.files[3]).is_err());
}

#[test]
fn omite_nombres_ambiguos_y_registros_incompletos_y_avisa_del_tope() {
    let list = parse_changes(b"? p/bien\0? p/\xff\0? p/../otra\0? p/cortado", "p/");
    assert!(list.partial);
    assert_eq!(list.files.len(), 1);
    assert_eq!(list.files[0].path, "bien");
    let list = parse_changes(&b"? a\0".repeat(agm_proto::GIT_MAX_FILES + 1), "");
    assert!(list.partial);
    assert_eq!(list.files.len(), agm_proto::GIT_MAX_FILES);
    for path in ["", "/", "/a", ".", "a/..", "..\\b", "C:/b", "a\0b"] {
        assert!(!valid_path(path), "{path:?}");
    }
}

#[cfg(unix)]
#[test]
fn no_sigue_directorios_sustituidos_por_enlaces() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path();
    setup(repo, &["init", "-q"]);
    let dir = repo.join("sub");
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("archivo"), "original").unwrap();
    let change = changes(&local(repo)).unwrap().files.remove(0);
    let other = tempfile::tempdir().unwrap();
    fs::write(other.path().join("archivo"), "otro proyecto").unwrap();
    fs::rename(&dir, repo.join("otra")).unwrap();
    std::os::unix::fs::symlink(other.path(), dir).unwrap();
    assert!(diff(&local(repo), &change).is_err());
}

#[cfg(unix)]
#[test]
fn comando_wsl_sin_shell_con_carpeta_literal_y_entorno_de_solo_lectura() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("A $b (λ) 'especial'");
    fs::create_dir(&repo).unwrap();
    setup(&repo, &["init", "-q"]);
    fs::write(repo.join("nuevo"), "texto").unwrap();
    let root = Root::Wsl {
        distro: "Ubuntu".into(),
        path: repo.to_str().unwrap().into(),
    };
    let cmd = command(&root, &["status", "--porcelain=v2", "-z"]).unwrap();
    let args: Vec<_> = cmd.get_args().map(|s| s.to_str().unwrap()).collect();
    assert_eq!(&args[..4], ["-d", "Ubuntu", "--exec", "env"]);
    assert!(args.contains(&"GIT_OPTIONAL_LOCKS=0"));
    // Ejecutar en Linux exactamente el argv que recibirá la distro tras --exec.
    let mut linux = agm_git::proc::command(args[3]);
    linux.args(&args[4..]).env("GIT_DIR", "/no-existe");
    let out = agm_git::exec(linux, Duration::from_secs(5), 4096).unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, b"? nuevo\0");
    assert!(!repo.join(".git/index").exists());
}
