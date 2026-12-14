//! Tareas por proyecto en `WorkspaceView` (story 162, FR-110, S335; architecture §18.2).
//!
//! - Lectura de `.agcia/tasks.toml` al abrir proyecto, al guardarlo en el editor y al abrir la paleta (comprobación
//!   de mtime en disco local / sha256 en WSL; sin sondeo).
//! - Atajos dinámicos globales validados por `agm_core::tasks::parse` / `check_dynamic`.
//! - Diálogo modal de confirmación de confianza por sha256 y elección de panel (nuevo Bash en `work_dir` o existente).
use super::*;
use crate::task_run::{PanelOption, TargetChoice, TaskRunEvent, TaskRunModel, TaskRunView};
use agm_core::settings::project_key;
use agm_core::shortcuts::{self, KeyChord};
use agm_core::tasks::{
    parse, sha256_hex, suggest, work_dir, Parsed, Sources, Suggestion, Task, MAX_FILE, MAX_SOURCE,
    TASKS_PATH,
};
use std::io::Read;
use std::path::Path;
use std::time::SystemTime;

#[derive(Clone, Debug, Default)]
pub(super) struct ProjectTasks {
    pub exists: bool,
    pub parsed: Parsed,
    pub mtime: Option<SystemTime>,
    pub size: Option<u64>,
    pub warned_sha: Option<String>,
}

pub(super) struct TaskRunSlot {
    view: Entity<TaskRunView>,
    pub(super) session: String,
    _guard: ModalGuard,
    _sub: Subscription,
}

#[derive(Debug)]
enum LoadResult {
    Unchanged,
    Missing,
    Loaded {
        parsed: Parsed,
        mtime: Option<SystemTime>,
        size: Option<u64>,
    },
}

fn active_overrides() -> Vec<KeyChord> {
    shortcuts::active()
        .overrides()
        .map(|(_, c)| c.clone())
        .collect()
}

pub(super) fn is_tasks_file_path(path: &str, root: Option<&Root>) -> bool {
    if let Some(r) = root {
        let expected = r.join(TASKS_PATH);
        if path
            .replace('\\', "/")
            .eq_ignore_ascii_case(&expected.replace('\\', "/"))
        {
            return true;
        }
    }
    let norm = path.replace('\\', "/");
    norm == TASKS_PATH || norm.ends_with("/.agcia/tasks.toml")
}

fn read_capped_file(path: &Path, max: usize) -> std::io::Result<Vec<u8>> {
    let f = std::fs::File::open(path)?;
    let mut buf = Vec::new();
    std::io::BufReader::new(f)
        .take((max + 1) as u64)
        .read_to_end(&mut buf)?;
    Ok(buf)
}

fn read_utf8_capped(bytes: Vec<u8>, max: usize) -> Option<String> {
    (bytes.len() <= max)
        .then(|| String::from_utf8(bytes).ok())
        .flatten()
}

fn load_tasks_blocking(
    root: &Root,
    pool: Option<&HelperPool>,
    prev_mtime: Option<SystemTime>,
    prev_size: Option<u64>,
    prev_sha: Option<&str>,
    taken: &[KeyChord],
) -> LoadResult {
    match root {
        Root::Local { .. } => {
            let full = root.join(TASKS_PATH);
            let p = Path::new(&full);
            let meta = match std::fs::metadata(p) {
                Ok(m) => m,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return LoadResult::Missing,
                Err(e) => {
                    return LoadResult::Loaded {
                        parsed: Parsed {
                            warning: Some(format!("No se pudo leer {TASKS_PATH}: {e}")),
                            ..Default::default()
                        },
                        mtime: None,
                        size: None,
                    };
                }
            };
            let mtime = meta.modified().ok();
            let size = Some(meta.len());
            if prev_mtime.is_some() && mtime == prev_mtime && size == prev_size {
                return LoadResult::Unchanged;
            }
            let bytes = match read_capped_file(p, MAX_FILE) {
                Ok(b) => b,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return LoadResult::Missing,
                Err(e) => {
                    return LoadResult::Loaded {
                        parsed: Parsed {
                            warning: Some(format!("No se pudo leer {TASKS_PATH}: {e}")),
                            ..Default::default()
                        },
                        mtime,
                        size,
                    };
                }
            };
            LoadResult::Loaded {
                parsed: parse(&bytes, taken),
                mtime,
                size,
            }
        }
        Root::Wsl { distro, .. } => {
            let Some(pool) = pool else {
                return LoadResult::Unchanged;
            };
            let full = root.join(TASKS_PATH);
            match pool.read_file_code(distro, &full, (MAX_FILE + 1) as u64) {
                Err((Some(c), _)) if c == agm_proto::CODE_NOENT => LoadResult::Missing,
                Err((_, m)) => LoadResult::Loaded {
                    parsed: Parsed {
                        warning: Some(format!("No se pudo leer {TASKS_PATH}: {m}")),
                        ..Default::default()
                    },
                    mtime: None,
                    size: None,
                },
                Ok((data, _trunc, _total)) => {
                    if data.len() <= MAX_FILE && prev_sha == Some(sha256_hex(&data).as_str()) {
                        return LoadResult::Unchanged;
                    }
                    let size = Some(data.len() as u64);
                    LoadResult::Loaded {
                        parsed: parse(&data, taken),
                        mtime: None,
                        size,
                    }
                }
            }
        }
    }
}

fn load_suggestions_blocking(root: &Root, pool: Option<&HelperPool>) -> Vec<Suggestion> {
    let (has_pnpm, has_yarn);
    let (mut pkg, mut mk, mut cargo) = (None, None, None);
    match root {
        Root::Local { .. } => {
            has_pnpm = Path::new(&root.join("pnpm-lock.yaml")).exists();
            has_yarn = Path::new(&root.join("yarn.lock")).exists();
            pkg = read_capped_file(Path::new(&root.join("package.json")), MAX_SOURCE)
                .ok()
                .and_then(|b| read_utf8_capped(b, MAX_SOURCE));
            mk = read_capped_file(Path::new(&root.join("Makefile")), MAX_SOURCE)
                .ok()
                .and_then(|b| read_utf8_capped(b, MAX_SOURCE));
            cargo = read_capped_file(Path::new(&root.join("Cargo.toml")), MAX_SOURCE)
                .ok()
                .and_then(|b| read_utf8_capped(b, MAX_SOURCE));
        }
        Root::Wsl { distro, .. } => {
            let Some(pool) = pool else {
                return vec![];
            };
            let names = [
                "pnpm-lock.yaml",
                "yarn.lock",
                "package.json",
                "Makefile",
                "Cargo.toml",
            ];
            let paths: Vec<String> = names.iter().map(|n| root.join(n)).collect();
            let cap = (MAX_SOURCE + 1) as u64;
            let read_wsl = |p: &str| {
                pool.read_file_code(distro, p, cap)
                    .ok()
                    .and_then(|(b, _, _)| read_utf8_capped(b, MAX_SOURCE))
            };
            match pool.stat(distro, &paths) {
                Ok(items) if items.len() == names.len() => {
                    has_pnpm = items[0].k != agm_proto::STAT_NONE;
                    has_yarn = items[1].k != agm_proto::STAT_NONE;
                    let ok_src = |it: &agm_proto::StatItem| {
                        it.k == agm_proto::STAT_FILE && it.size <= MAX_SOURCE as u64
                    };
                    if ok_src(&items[2]) {
                        pkg = read_wsl(&paths[2]);
                    }
                    if ok_src(&items[3]) {
                        mk = read_wsl(&paths[3]);
                    }
                    if ok_src(&items[4]) {
                        cargo = read_wsl(&paths[4]);
                    }
                }
                _ => {
                    has_pnpm = pool.read_file_code(distro, &paths[0], 0).is_ok();
                    has_yarn = pool.read_file_code(distro, &paths[1], 0).is_ok();
                    pkg = read_wsl(&paths[2]);
                    mk = read_wsl(&paths[3]);
                    cargo = read_wsl(&paths[4]);
                }
            }
        }
    }
    let mut locks: Vec<&str> = Vec::new();
    if has_pnpm {
        locks.push("pnpm-lock.yaml");
    }
    if has_yarn {
        locks.push("yarn.lock");
    }
    suggest(&Sources {
        package_json: pkg.as_deref(),
        makefile: mk.as_deref(),
        cargo_toml: cargo.as_deref(),
        root_files: &locks,
    })
}

fn save_tasks_blocking(
    root: &Root,
    pool: Option<&HelperPool>,
    bytes: &[u8],
    expect_sha256: Option<&str>,
) -> Result<(), String> {
    if bytes.len() > MAX_FILE {
        return Err(format!(
            "tasks.toml supera el tope de {} KiB",
            MAX_FILE / 1024
        ));
    }
    match root {
        Root::Local { path } => {
            let dir = Path::new(path).join(".agcia");
            let file = dir.join("tasks.toml");
            match expect_sha256 {
                Some(exp) => {
                    let cur = read_capped_file(&file, MAX_FILE)
                        .map_err(|_| "tasks.toml ya no existe en disco".to_string())?;
                    if sha256_hex(&cur) != exp {
                        return Err("tasks.toml cambió en disco desde que se abrió Ajustes".into());
                    }
                }
                None => {
                    if file.exists() {
                        return Err("tasks.toml ya existe en disco".into());
                    }
                }
            }
            agm_core::state::write_atomic(&dir, "tasks.toml", bytes)
                .map_err(|e| format!("No se pudo guardar tasks.toml: {e}"))
        }
        Root::Wsl { distro, path } => {
            let Some(pool) = pool else {
                return Err("Sin helper de WSL para escribir .agcia/tasks.toml".into());
            };
            let agcia_dir = root.join(".agcia");
            match pool.stat(distro, std::slice::from_ref(&agcia_dir)) {
                Ok(items) if items.first().is_some_and(|it| it.k == agm_proto::STAT_NONE) => {
                    let req = agm_proto::FsOpReq {
                        op: agm_proto::FsOpKind::Mkdir,
                        src: vec![],
                        dst: agcia_dir,
                        root: path.clone(),
                        conflict: agm_proto::FsConflict::Fail,
                        allow_src: vec![],
                        permanent: false,
                        keep_going: false,
                    };
                    let res = pool.fs_op(
                        distro,
                        &req,
                        &std::sync::atomic::AtomicBool::new(false),
                        |_| {},
                    );
                    if let Some(e) = res.error.filter(|e| e.code != agm_proto::FS_CONFLICT) {
                        return Err(format!("No se pudo crear .agcia: {}", e.message));
                    }
                }
                Ok(items) if items.first().is_some_and(|it| it.k != agm_proto::STAT_DIR) => {
                    return Err(".agcia existe y no es un directorio".into());
                }
                _ => {}
            }
            pool.write_file(
                distro,
                &root.join(TASKS_PATH),
                expect_sha256,
                expect_sha256.is_none(),
                bytes,
            )
            .map(|_| ())
            .map_err(|e| match e {
                agm_core::tree::WriteFail::Conflict(m)
                | agm_core::tree::WriteFail::Perm(m)
                | agm_core::tree::WriteFail::Io(m) => m,
            })
        }
    }
}

fn dir_exists_blocking(
    root: Option<&Root>,
    pool: Option<&HelperPool>,
    task: &Task,
) -> Result<(), String> {
    let Some(rel) = &task.dir else {
        return Ok(());
    };
    let Some(root) = root else {
        return Ok(());
    };
    match root {
        Root::Local { path } => {
            let full = work_dir(path, task);
            if Path::new(&full).is_dir() {
                Ok(())
            } else {
                Err(format!("El directorio de la tarea no existe: {rel}"))
            }
        }
        Root::Wsl { distro, path } => {
            let Some(pool) = pool else {
                return Ok(());
            };
            let full = work_dir(path, task);
            match pool.stat(distro, &[full]) {
                Ok(items) if items.first().is_some_and(|it| it.k == agm_proto::STAT_DIR) => Ok(()),
                Ok(_) => Err(format!("El directorio de la tarea no existe: {rel}")),
                Err(_) => Ok(()),
            }
        }
    }
}

fn format_tasks_warning(p: &Parsed) -> String {
    if let Some(w) = &p.warning {
        return format!("Tareas: {w}");
    }
    if let Some(it) = p.issues.first() {
        let extra = if p.issues.len() > 1 {
            format!(" (+{} más)", p.issues.len() - 1)
        } else {
            String::new()
        };
        return match &it.name {
            Some(n) => format!("Tareas ({n}): {}{extra}", it.reason),
            None => format!("Tareas (#{}): {}{extra}", it.index, it.reason),
        };
    }
    String::new()
}

impl WorkspaceView {
    fn root_key(root: &Root) -> String {
        project_key(root.path())
    }

    pub(super) fn active_tasks(&self) -> Vec<Task> {
        let Some(root) = self.active_root() else {
            return vec![];
        };
        let key = Self::root_key(&root);
        self.project_tasks
            .get(&key)
            .map(|pt| pt.parsed.tasks.clone())
            .unwrap_or_default()
    }

    pub(super) fn active_project_tasks(&self) -> Option<(String, ProjectTasks)> {
        let root = self.active_root()?;
        let key = Self::root_key(&root);
        let name = file_menu::display_name(root.path());
        let pt = self.project_tasks.get(&key).cloned().unwrap_or_default();
        Some((name, pt))
    }

    /// Carga `.agcia/tasks.toml` para todas las pestañas abiertas (arranque tras primer frame o tras reasignar atajos).
    pub(super) fn refresh_all_tasks(&mut self, force: bool, cx: &mut Context<Self>) {
        let Some(tc) = &self.cfg.tree else {
            return;
        };
        let mut seen = HashSet::new();
        let roots: Vec<Root> = self
            .ws
            .tabs
            .iter()
            .filter_map(|t| (tc.root_for)(t))
            .filter(|r| seen.insert(Self::root_key(r)))
            .collect();
        for r in roots {
            self.refresh_tasks_for_root(r, force, false, cx);
        }
    }

    /// Carga `.agcia/tasks.toml` de la pestaña `session` (si tiene raíz).
    pub(super) fn refresh_tasks_for_session(
        &mut self,
        session: &str,
        force: bool,
        update_palette: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(tc) = &self.cfg.tree else {
            return;
        };
        let Some(root) = self
            .ws
            .tabs
            .iter()
            .find(|t| t.session == session)
            .and_then(|t| (tc.root_for)(t))
        else {
            return;
        };
        self.refresh_tasks_for_root(root, force, update_palette, cx);
    }

    pub(super) fn refresh_tasks_for_active(
        &mut self,
        force: bool,
        update_palette: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(root) = self.active_root() {
            self.refresh_tasks_for_root(root, force, update_palette, cx);
        }
    }

    pub(super) fn refresh_tasks_for_root(
        &mut self,
        root: Root,
        force: bool,
        update_palette: bool,
        cx: &mut Context<Self>,
    ) {
        let key = Self::root_key(&root);
        let prev = if force {
            None
        } else {
            self.project_tasks.get(&key).cloned()
        };
        let prev_mtime = prev.as_ref().and_then(|p| p.mtime);
        let prev_size = prev.as_ref().and_then(|p| p.size);
        let prev_sha = prev
            .as_ref()
            .filter(|p| p.exists)
            .map(|p| p.parsed.sha256.clone());
        let pool = self.cfg.tree.as_ref().map(|t| t.pool.clone());
        let taken = active_overrides();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    load_tasks_blocking(
                        &root,
                        pool.as_deref(),
                        prev_mtime,
                        prev_size,
                        prev_sha.as_deref(),
                        &taken,
                    )
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.apply_loaded_tasks(&key, res, update_palette, cx);
            });
        })
        .detach();
    }

    fn apply_loaded_tasks(
        &mut self,
        key: &str,
        res: LoadResult,
        update_palette: bool,
        cx: &mut Context<Self>,
    ) {
        match res {
            LoadResult::Unchanged => return,
            LoadResult::Missing => {
                let had = self.project_tasks.get(key).is_some_and(|p| p.exists);
                self.project_tasks
                    .insert(key.to_string(), ProjectTasks::default());
                if !had && !update_palette {
                    return;
                }
            }
            LoadResult::Loaded {
                parsed,
                mtime,
                size,
            } => {
                let sha = parsed.sha256.clone();
                for it in &parsed.issues {
                    (self.cfg.log)(format!(
                        "tareas: aviso #{} ({:?}): {}",
                        it.index, it.name, it.reason
                    ));
                }
                if let Some(w) = &parsed.warning {
                    (self.cfg.log)(format!("tareas: {w}"));
                }
                let prev_warned = self
                    .project_tasks
                    .get(key)
                    .and_then(|p| p.warned_sha.clone());
                let mut warned_sha = prev_warned.clone();
                if parsed.warning.is_some() || !parsed.issues.is_empty() {
                    if prev_warned.as_deref() != Some(&sha) {
                        warned_sha = Some(sha);
                        let is_active = self
                            .active_root()
                            .is_some_and(|r| Self::root_key(&r) == key);
                        if is_active {
                            self.notice = Some(format_tasks_warning(&parsed));
                        }
                    }
                } else {
                    warned_sha = None;
                }
                self.project_tasks.insert(
                    key.to_string(),
                    ProjectTasks {
                        exists: true,
                        parsed,
                        mtime,
                        size,
                        warned_sha,
                    },
                );
            }
        }
        if update_palette {
            self.sync_palette_commands(cx);
        }
        if self.settings_active {
            self.sync_settings_tasks(cx);
        }
        cx.notify();
    }

    fn sync_palette_commands(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.palette.as_ref().map(|p| p.view.clone()) else {
            return;
        };
        let ctx = self.cmd_ctx();
        let mut cmds = file_menu::commands(&ctx);
        cmds.extend(file_menu::prompt_commands(&self.prompt_names(), &ctx));
        cmds.extend(file_menu::task_commands(&self.active_tasks(), &ctx));
        cmds.extend(file_menu::layout_commands(&self.layout_names(), &ctx));
        p.update(cx, |v, cx| v.update_commands(cmds, cx));
    }

    pub(super) fn sync_settings_tasks(&self, cx: &mut Context<Self>) {
        let Some(sv) = self.settings.clone() else {
            return;
        };
        let trust_note = self.cfg.tasks_trust.as_ref().and_then(|ts| {
            ts.warning().map(str::to_string).or_else(|| {
                ts.read_only().then(|| {
                    "tasks-trust.json es de solo lectura: volverá a pedir confirmación".into()
                })
            })
        });
        match self.active_project_tasks() {
            Some((name, pt)) => {
                sv.update(cx, |v, cx| {
                    v.set_tasks_state(Some(name), pt.exists, pt.parsed, trust_note, cx)
                });
            }
            None => {
                sv.update(cx, |v, cx| {
                    v.set_tasks_state(None, false, Parsed::default(), trust_note, cx)
                });
            }
        }
    }

    pub(super) fn load_settings_tasks(&mut self, cx: &mut Context<Self>) {
        self.sync_settings_tasks(cx);
        let Some(root) = self.active_root() else {
            if let Some(sv) = self.settings.clone() {
                sv.update(cx, |v, cx| {
                    v.set_tasks_loading(false, cx);
                    v.set_tasks_suggestions(vec![], cx);
                });
            }
            return;
        };
        // Refresca tasks.toml (con comprobación de mtime) y busca sugerencias en segundo plano.
        self.refresh_tasks_for_root(root.clone(), false, false, cx);
        let pool = self.cfg.tree.as_ref().map(|t| t.pool.clone());
        if let Some(sv) = self.settings.clone() {
            sv.update(cx, |v, cx| v.set_tasks_loading(true, cx));
        }
        let key = Self::root_key(&root);
        cx.spawn(async move |this, cx| {
            let sugs = cx
                .background_executor()
                .spawn(async move { load_suggestions_blocking(&root, pool.as_deref()) })
                .await;
            let _ = this.update(cx, |this, cx| {
                let still_same = this
                    .active_root()
                    .is_some_and(|r| Self::root_key(&r) == key);
                if still_same {
                    if let Some(sv) = this.settings.clone() {
                        sv.update(cx, |v, cx| v.set_tasks_suggestions(sugs, cx));
                    }
                }
            });
        })
        .detach();
    }

    pub(super) fn save_tasks_from_settings(
        &mut self,
        bytes: Vec<u8>,
        expect_sha256: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.active_root() else {
            if let Some(sv) = self.settings.clone() {
                sv.update(cx, |v, cx| {
                    v.tasks_save_failed("No hay proyecto activo".into(), cx)
                });
            }
            return;
        };
        let key = Self::root_key(&root);
        let pool = self.cfg.tree.as_ref().map(|t| t.pool.clone());
        let taken = active_overrides();
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move {
                    save_tasks_blocking(&root, pool.as_deref(), &bytes, expect_sha256.as_deref())
                        .map(|()| {
                            let parsed = parse(&bytes, &taken);
                            let mtime = match &root {
                                Root::Local { .. } => std::fs::metadata(root.join(TASKS_PATH))
                                    .ok()
                                    .and_then(|m| m.modified().ok()),
                                Root::Wsl { .. } => None,
                            };
                            (parsed, mtime, Some(bytes.len() as u64))
                        })
                })
                .await;
            let _ = this.update(cx, |this, cx| match r {
                Ok((parsed, mtime, size)) => {
                    this.project_tasks.insert(
                        key,
                        ProjectTasks {
                            exists: true,
                            parsed: parsed.clone(),
                            mtime,
                            size,
                            warned_sha: None,
                        },
                    );
                    if let Some(sv) = this.settings.clone() {
                        sv.update(cx, |v, cx| v.tasks_saved(true, parsed, cx));
                    }
                }
                Err(msg) => {
                    if let Some(sv) = this.settings.clone() {
                        sv.update(cx, |v, cx| v.tasks_save_failed(msg, cx));
                    }
                }
            });
        })
        .detach();
    }

    pub(super) fn revoke_task_trust(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.active_root() else {
            return;
        };
        if let Some(ts) = &self.cfg.tasks_trust {
            ts.revoke(root.path());
        } else {
            self.session_trust.revoke(root.path());
        }
        (self.cfg.log)(format!("tareas: confianza revocada para {}", root.path()));
        cx.notify();
    }

    /// Comprueba si `ks` corresponde al atajo dinámico de alguna tarea del proyecto activo.
    pub(super) fn match_task_shortcut(&self, ks: &Keystroke) -> Option<usize> {
        if self.special() || self.ws.tabs.is_empty() || self.opening_shown().is_some() {
            return None;
        }
        let m = &ks.modifiers;
        if shortcuts::is_altgr_text(m.control, m.alt, ks.key_char.as_deref()) {
            return None;
        }
        let chord = crate::keys::chord_of(ks)?;
        let tasks = self.active_tasks();
        tasks.iter().position(|t| t.key.as_ref() == Some(&chord))
    }

    fn is_task_trusted(&self, project_path: &str, sha256: &str, task_name: &str) -> bool {
        match &self.cfg.tasks_trust {
            Some(ts) => ts.is_trusted(project_path, sha256, task_name),
            None => self
                .session_trust
                .is_trusted(project_path, sha256, task_name),
        }
    }

    fn record_task_trust(&mut self, project_path: &str, sha256: &str, task_name: &str) {
        match &self.cfg.tasks_trust {
            Some(ts) => {
                ts.trust(project_path, sha256, task_name);
            }
            None => {
                self.session_trust.trust(project_path, sha256, task_name);
            }
        }
    }

    /// Abre el diálogo de confirmación de confianza / selección de panel para la tarea `idx` del proyecto activo.
    pub(super) fn trigger_task(&mut self, idx: usize, window: &Window, cx: &mut Context<Self>) {
        if self.special() || self.confirm.is_some() {
            return;
        }
        let Some(tab) = self.ws.tabs.get(self.ws.active).cloned() else {
            return;
        };
        let Some(root) = self.active_root() else {
            return;
        };
        let key = Self::root_key(&root);
        let Some(pt) = self.project_tasks.get(&key).cloned() else {
            return;
        };
        let Some(task) = pt.parsed.tasks.get(idx).cloned() else {
            (self.cfg.log)(format!("tareas: índice {idx} no existe; ignorado"));
            return;
        };
        self.palette = None;
        self.history = None;
        self.file_menu = None;
        self.help_menu = None;
        self.prev_focus = self.focus_kind(window, cx);

        let sha256 = pt.parsed.sha256.clone();
        let project_path = root.path().to_string();
        let trusted = self.is_task_trusted(&project_path, &sha256, &task.name);
        let read_only_trust = self
            .cfg
            .tasks_trust
            .as_ref()
            .is_some_and(|ts| ts.read_only());

        let options: Vec<PanelOption> = self
            .views
            .get(self.ws.active)
            .map(|tp| {
                crate::term_list::rows(tp)
                    .into_iter()
                    .filter_map(|r| {
                        tp.panes.get(&r.id).map(|p| PanelOption {
                            id: r.id,
                            label: r.label,
                            alive: p.view.read(cx).session_alive(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();

        let dir_label = match &task.dir {
            Some(d) => format!("Raíz / {d}"),
            None => "Raíz del proyecto".into(),
        };
        let model = TaskRunModel::new(task, dir_label, trusted, read_only_trust, options);
        let view = cx.new(|_| TaskRunView::new(model));
        let _guard = self.gate.block();
        let tab_session = tab.session.clone();
        let _sub = cx.subscribe_in(
            &view,
            window,
            move |this, _v, ev: &TaskRunEvent, window, cx| {
                this.task_run = None;
                this.restore = this.prev_focus;
                this.focus_pending = true;
                this.focus_now(this.prev_focus, cx);
                match ev {
                    TaskRunEvent::Cancel => {
                        (this.cfg.log)("tarea: ejecución cancelada".into());
                    }
                    TaskRunEvent::Run {
                        task,
                        target,
                        confirm_trust,
                    } => {
                        this.run_task_target(
                            &tab_session,
                            &project_path,
                            &sha256,
                            task.clone(),
                            *target,
                            *confirm_trust,
                            window,
                            cx,
                        );
                    }
                }
                cx.notify();
            },
        );
        self.task_run = Some(TaskRunSlot {
            view,
            session: tab.session,
            _guard,
            _sub,
        });
        self.focus_pending = true;
        cx.notify();
    }

    #[allow(clippy::too_many_arguments)]
    fn run_task_target(
        &mut self,
        tab_session: &str,
        project_path: &str,
        sha256: &str,
        task: Task,
        target: TargetChoice,
        confirm_trust: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab_idx) = self.ws.tabs.iter().position(|t| t.session == tab_session) else {
            return;
        };
        match target {
            TargetChoice::Pane(pane_id) => {
                let pane_view = self
                    .views
                    .get(tab_idx)
                    .and_then(|tp| tp.panes.get(&pane_id))
                    .map(|p| p.view.clone());
                let Some(pv) = pane_view else {
                    self.notice =
                        Some("El panel elegido ya no existe: no se ejecutó la tarea".into());
                    cx.notify();
                    return;
                };
                if !pv.read(cx).session_alive() {
                    self.notice = Some(
                        "No hay sesión viva en el panel elegido: no se ejecutó la tarea".into(),
                    );
                    cx.notify();
                    return;
                }
                if confirm_trust {
                    self.record_task_trust(project_path, sha256, &task.name);
                }
                if self.ws.active != tab_idx {
                    self.activate(tab_idx, cx);
                }
                self.focus_pane(pane_id, cx);
                let ok = pv.update(cx, |v, cx| v.run_task(&task, cx));
                if !ok {
                    self.notice = Some(
                        "No hay sesión viva en el panel elegido: no se ejecutó la tarea".into(),
                    );
                }
                cx.notify();
            }
            TargetChoice::NewPanel => {
                if confirm_trust {
                    self.record_task_trust(project_path, sha256, &task.name);
                }
                let root = self
                    .cfg
                    .tree
                    .as_ref()
                    .and_then(|tc| (tc.root_for)(&self.ws.tabs[tab_idx]));
                let pool = self.cfg.tree.as_ref().map(|tc| tc.pool.clone());
                let cwd = work_dir(&self.ws.tabs[tab_idx].cwd, &task);
                if task.dir.is_some() {
                    let task_clone = task.clone();
                    let tab_sess = tab_session.to_string();
                    cx.spawn_in(window, async move |this, cx| {
                        let check = cx
                            .background_executor()
                            .spawn(async move {
                                dir_exists_blocking(root.as_ref(), pool.as_deref(), &task_clone)
                            })
                            .await;
                        let _ = this.update_in(cx, |this, window, cx| match check {
                            Ok(()) => {
                                if this.ws.tabs.get(this.ws.active).map(|t| t.session.as_str())
                                    != Some(tab_sess.as_str())
                                {
                                    if let Some(i) =
                                        this.ws.tabs.iter().position(|t| t.session == tab_sess)
                                    {
                                        this.activate(i, cx);
                                    } else {
                                        return;
                                    }
                                }
                                this.add_pane_full(
                                    None,
                                    PaneKind::Bash,
                                    Vec::new(),
                                    Some(cwd),
                                    Some(task),
                                    window,
                                    cx,
                                );
                            }
                            Err(e) => {
                                this.notice = Some(e);
                                cx.notify();
                            }
                        });
                    })
                    .detach();
                } else {
                    if self.ws.active != tab_idx {
                        self.activate(tab_idx, cx);
                    }
                    self.add_pane_full(
                        None,
                        PaneKind::Bash,
                        Vec::new(),
                        Some(cwd),
                        Some(task),
                        window,
                        cx,
                    );
                }
            }
        }
    }

    pub(super) fn task_run_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        match self.task_run.as_ref().map(|t| t.view.clone()) {
            Some(v) => v.update(cx, |v, cx| v.key(ev, cx)),
            None => false,
        }
    }

    pub(super) fn task_run_view(&self) -> Option<Entity<TaskRunView>> {
        self.task_run.as_ref().map(|t| t.view.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::{
        dir_exists_blocking, is_tasks_file_path, load_suggestions_blocking, load_tasks_blocking,
        save_tasks_blocking, LoadResult,
    };
    use agm_core::tasks::parse;
    use agm_core::tree::Root;

    fn tmp(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!(
            "agm-tasks-ui-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn carga_local_y_shortcut_por_mtime() {
        let d = tmp("mtime");
        let root = Root::Local {
            path: d.to_string_lossy().into_owned(),
        };
        assert!(matches!(
            load_tasks_blocking(&root, None, None, None, None, &[]),
            LoadResult::Missing
        ));
        std::fs::create_dir_all(d.join(".agcia")).unwrap();
        std::fs::write(
            d.join(".agcia/tasks.toml"),
            b"[[task]]\nname='dev'\ncommand='pnpm dev'\n",
        )
        .unwrap();
        let LoadResult::Loaded {
            parsed,
            mtime,
            size,
        } = load_tasks_blocking(&root, None, None, None, None, &[])
        else {
            panic!("esperado Loaded");
        };
        assert_eq!(parsed.tasks.len(), 1);
        assert!(mtime.is_some());
        // Mismo mtime y tamaño: no vuelve a leer ni parsear
        assert!(matches!(
            load_tasks_blocking(&root, None, mtime, size, None, &[]),
            LoadResult::Unchanged
        ));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn sugerencias_y_guardado_local_y_comprobacion_de_dir() {
        let d = tmp("sug");
        std::fs::write(d.join("pnpm-lock.yaml"), b"").unwrap();
        std::fs::write(d.join("package.json"), br#"{"scripts":{"dev":"vite"}}"#).unwrap();
        std::fs::create_dir_all(d.join("apps/web")).unwrap();
        let root = Root::Local {
            path: d.to_string_lossy().into_owned(),
        };
        let sugs = load_suggestions_blocking(&root, None);
        assert_eq!(sugs.len(), 1);
        assert_eq!(sugs[0].command, "pnpm run dev");

        let bytes = b"[[task]]\nname='web'\ncommand='pnpm dev'\ndir='apps/web'\n";
        save_tasks_blocking(&root, None, bytes, None).unwrap();
        // Conflicto si expect_sha256 no coincide
        assert!(save_tasks_blocking(&root, None, bytes, Some(&"0".repeat(64))).is_err());

        let parsed = parse(bytes, &[]);
        assert!(dir_exists_blocking(Some(&root), None, &parsed.tasks[0]).is_ok());

        let bad_dir = parse(
            b"[[task]]\nname='bad'\ncommand='pnpm dev'\ndir='no-existe'\n",
            &[],
        );
        assert!(dir_exists_blocking(Some(&root), None, &bad_dir.tasks[0]).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn detecta_ruta_tasks_toml() {
        let r = Root::Wsl {
            distro: "Ubuntu".into(),
            path: "/home/u/p".into(),
        };
        assert!(is_tasks_file_path("/home/u/p/.agcia/tasks.toml", Some(&r)));
        assert!(!is_tasks_file_path("/home/u/p/src/main.rs", Some(&r)));
        assert!(is_tasks_file_path(r"C:\proj\.agcia\tasks.toml", None));
    }
}
