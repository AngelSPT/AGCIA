//! Modelo del tab «Trabajo» del panel de uso (story 65, FR-46; S123; architecture §10.5b). Por cada proyecto abierto en AGCIA:
//! sesiones de Claude (cantidad y últimas 5, sin texto), tiempo activo (regla S120, suma de `UsageSession::active_ms`), rama y
//! commits del día (recuento y asuntos) y recuento de stories de `PROJECT-STATE.md` (`agf`). Solo lectura.
//!
//! - Mapeo proyecto ↔ transcripts: Claude Code guarda las sesiones de un `cwd` en `~/.claude/projects/<cwd codificado>`, donde
//!   cada carácter que no es `[A-Za-z0-9]` pasa a `-` ([`encode_dir`]). La codificación no es inyectiva (`/a/b-c` y `/a/b/c`
//!   dan lo mismo): si dos proyectos abiertos chocan, no se reparte nada y se marca `ambiguous` (mejor sin cifra que una
//!   falsa). Las carpetas de worktrees de Claude (`<cwd>/.claude/worktrees/<n>`) suman a su proyecto. Una carpeta de Windows
//!   (`C:\x`) se busca como `/mnt/c/x` (sesiones lanzadas desde WSL con ese `cwd`); sin ellas, aparece sin sesiones.
//! - E/S: [`fetch`] (bloqueante, hilo de fondo): una petición de uso al helper con `work_roots` (el helper consulta las raíces
//!   WSL, sin sondeo) y `agm-git` en proceso para las carpetas de Windows. El resto ([`build`]) es puro.
use crate::agf::{self, AgfState};
use crate::tree::{HelperPool, Root, UsageFail};
use crate::usage as um;
use agm_proto::{UsageData, UsageReq, UsageSession, WorkRepo};

/// Sesiones recientes que se listan por proyecto.
pub const LAST_SESSIONS: usize = 5;
/// Separador que Claude Code deja (tras codificar) entre el proyecto y la carpeta de un worktree propio.
const WORKTREE_MARK: &str = "--claude-worktrees-";

/// Un proyecto abierto en AGCIA.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkProject {
    pub name: String,
    pub root: Root,
}

/// Nombre de carpeta de `~/.claude/projects` para un `cwd`: todo carácter que no es `[A-Za-z0-9]` pasa a `-` (uno por unidad
/// UTF-16, como hace Claude Code, que lo calcula en JavaScript).
pub fn encode_dir(path: &str) -> String {
    path.encode_utf16()
        .map(|u| {
            if u < 128 && (u as u8).is_ascii_alphanumeric() {
                u as u8 as char
            } else {
                '-'
            }
        })
        .collect()
}

/// Ruta Linux donde buscar los transcripts de la raíz: la propia (WSL) o `/mnt/<unidad>/…` (Windows).
pub fn linux_path(root: &Root) -> String {
    match root {
        Root::Wsl { path, .. } => path.trim_end_matches('/').to_string(),
        Root::Local { path } => {
            let p = path.trim().replace('\\', "/");
            let b = p.as_bytes();
            if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
                format!(
                    "/mnt/{}{}",
                    (b[0] as char).to_ascii_lowercase(),
                    p[2..].trim_end_matches('/')
                )
            } else {
                p.trim_end_matches('/').to_string()
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionRow {
    pub start_ms: u64,
    pub end_ms: u64,
    pub active_ms: u64,
    pub turns: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectWork {
    pub name: String,
    /// Ruta tal como la eligió el usuario.
    pub path: String,
    pub sessions: u32,
    /// Suma del tiempo activo de sus sesiones (S120; incluye subagentes).
    pub active_ms: u64,
    /// Las más recientes primero, hasta [`LAST_SESSIONS`].
    pub last: Vec<SessionRow>,
    /// Otro proyecto abierto comparte la carpeta codificada: no se pueden repartir sus sesiones.
    pub ambiguous: bool,
    /// `None` = el helper no sabe dar la rama y los commits (versión anterior) o no se consultó.
    pub repo: Option<WorkRepo>,
    /// `None` = sin `PROJECT-STATE.md` (o ilegible): no se muestra nada.
    pub stories: Option<AgfState>,
}

/// Resultado de una carga.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Work {
    pub rows: Vec<ProjectWork>,
    pub generated_ms: u64,
    pub off_min: i64,
    /// La lista de sesiones del helper llegó truncada (las cifras de proyectos con actividad antigua son ≈).
    pub truncated: bool,
}

/// Clave de comparación de la carpeta de un proyecto (Windows no distingue mayúsculas).
fn key(root: &Root) -> String {
    let k = encode_dir(&linux_path(root));
    if matches!(root, Root::Local { .. }) {
        k.to_lowercase()
    } else {
        k
    }
}

/// ¿La carpeta de transcripts `folder` pertenece al proyecto de clave `k`? Exacta o carpeta de un worktree suyo.
fn belongs(folder: &str, k: &str, ci: bool) -> bool {
    let f = if ci {
        folder.to_lowercase()
    } else {
        folder.to_string()
    };
    f == k || f.starts_with(&format!("{k}{WORKTREE_MARK}"))
}

/// Reparte las sesiones del helper entre los proyectos. Devuelve, por proyecto, sus sesiones y si es ambiguo.
fn attribute<'a>(
    projects: &[WorkProject],
    sessions: &'a [UsageSession],
) -> Vec<(Vec<&'a UsageSession>, bool)> {
    let keys: Vec<String> = projects.iter().map(|p| key(&p.root)).collect();
    // ruta real normalizada: dos pestañas de la misma carpeta no chocan; dos carpetas con la misma clave, sí
    let paths: Vec<String> = projects
        .iter()
        .map(|p| linux_path(&p.root).to_lowercase())
        .collect();
    (0..projects.len())
        .map(|i| {
            let ambiguous =
                (0..projects.len()).any(|j| j != i && keys[j] == keys[i] && paths[j] != paths[i]);
            if ambiguous {
                return (vec![], true);
            }
            let ci = matches!(projects[i].root, Root::Local { .. });
            (
                sessions
                    .iter()
                    .filter(|s| {
                        matches!(
                            s.agent.as_str(),
                            "claude" | "antigravity" | "codex" | "opencode"
                        ) && belongs(&s.project, &keys[i], ci)
                    })
                    .collect(),
                false,
            )
        })
        .collect()
}

/// Construye las filas (puro). `repos` y `stories` van en el orden de `projects`. Los proyectos con sesiones van primero,
/// por actividad más reciente; el resto conserva el orden de las pestañas.
pub fn build(
    projects: &[WorkProject],
    data: &UsageData,
    repos: Vec<Option<WorkRepo>>,
    stories: Vec<Option<AgfState>>,
    off_min: i64,
) -> Work {
    let attr = attribute(projects, &data.sessions);
    let mut rows: Vec<ProjectWork> = projects
        .iter()
        .zip(attr)
        .enumerate()
        .map(|(i, (p, (mut ss, ambiguous)))| {
            ss.sort_by(|a, b| b.end_ms.cmp(&a.end_ms).then_with(|| a.id.cmp(&b.id)));
            ProjectWork {
                name: p.name.clone(),
                path: p.root.path().to_string(),
                sessions: ss.len() as u32,
                active_ms: ss.iter().map(|s| s.active_ms).sum(),
                last: ss
                    .iter()
                    .take(LAST_SESSIONS)
                    .map(|s| SessionRow {
                        start_ms: s.start_ms,
                        end_ms: s.end_ms,
                        active_ms: s.active_ms,
                        turns: s.turns,
                    })
                    .collect(),
                ambiguous,
                repo: repos.get(i).cloned().flatten(),
                stories: stories.get(i).cloned().flatten(),
            }
        })
        .collect();
    rows.sort_by_key(|r| std::cmp::Reverse(r.last.first().map_or(0, |s| s.end_ms)));
    Work {
        rows,
        generated_ms: data.generated_ms,
        off_min,
        truncated: data.sessions_truncated,
    }
}

/// Carga bloqueante (hilo de fondo): una petición de uso al helper (sesiones + git de las raíces WSL), git en proceso para
/// las carpetas de Windows y `PROJECT-STATE.md` de cada raíz. `Err` solo si falla la petición al helper (sin él no hay
/// sesiones: se avisa como en el tab «Uso de IA»).
pub fn fetch(
    pool: &HelperPool,
    distro: &str,
    projects: &[WorkProject],
    now_ms: u64,
    cancel: &std::sync::atomic::AtomicBool,
    on_progress: impl FnMut(&agm_proto::UsageProgress),
) -> Result<Work, UsageFail> {
    let off_min = crate::clock::local_offset_min(now_ms);
    let day_start = um::day_start_ms(um::local_day(now_ms as i64, off_min), off_min).max(0) as u64;
    let mut roots: Vec<String> = vec![];
    for p in projects {
        if let Root::Wsl { path, .. } = &p.root {
            if !roots.contains(path) {
                roots.push(path.clone());
            }
        }
    }
    let req = UsageReq {
        range: "all".into(),
        work_roots: roots,
        day_start_ms: day_start,
        ..Default::default()
    };
    let data = pool.usage(distro, &req, cancel, on_progress)?;
    let mut repos = vec![];
    let mut stories = vec![];
    for p in projects {
        repos.push(match &p.root {
            Root::Wsl { path, .. } => data
                .work_ok
                .then(|| data.work.iter().find(|w| w.root == *path).cloned())
                .flatten(),
            Root::Local { path } => Some(agm_git::work_repo(
                std::path::Path::new(path),
                day_start / 1000,
            )),
        });
        stories.push(agf::read(&p.root, pool));
    }
    Ok(build(projects, &data, repos, stories, off_min))
}

/// «24 nov 09:12» (hora local con `off_min`).
pub fn fmt_time(ms: u64, off_min: i64) -> String {
    let day = um::local_day(ms as i64, off_min);
    let min_of_day = (ms as i64 + off_min * 60_000).rem_euclid(um::DAY_MS) / 60_000;
    format!(
        "{} {:02}:{:02}",
        um::fmt_day(day),
        min_of_day / 60,
        min_of_day % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wsl(p: &str) -> Root {
        Root::Wsl {
            distro: "d".into(),
            path: p.into(),
        }
    }
    fn proj(name: &str, root: Root) -> WorkProject {
        WorkProject {
            name: name.into(),
            root,
        }
    }
    fn sess(project: &str, id: &str, end: u64, active: u64) -> UsageSession {
        UsageSession {
            project: project.into(),
            id: id.into(),
            agent: "claude".into(),
            start_ms: end - 1000,
            end_ms: end,
            active_ms: active,
            turns: 3,
        }
    }

    #[test]
    fn codifica_como_claude_code() {
        assert_eq!(
            encode_dir("/home/angel/PROYECTOS/gestor-multiproyecto"),
            "-home-angel-PROYECTOS-gestor-multiproyecto"
        );
        assert_eq!(
            encode_dir("/home/angel/.claude/worktrees/a_b"),
            "-home-angel--claude-worktrees-a-b"
        );
        assert_eq!(
            encode_dir("/mnt/c/Users/angel/dev/mi proyecto"),
            "-mnt-c-Users-angel-dev-mi-proyecto"
        );
        // un carácter no ASCII = una unidad UTF-16 = un guion; un emoji (par sustituto) = dos
        assert_eq!(encode_dir("/x/ñu😀"), "-x--u--");
    }

    #[test]
    fn carpeta_de_windows_se_busca_bajo_mnt() {
        assert_eq!(
            linux_path(&Root::Local {
                path: r"C:\Users\angel\dev\app\".into()
            }),
            "/mnt/c/Users/angel/dev/app"
        );
        assert_eq!(
            linux_path(&Root::Local {
                path: "D:/x".into()
            }),
            "/mnt/d/x"
        );
        assert_eq!(linux_path(&wsl("/home/u/p/")), "/home/u/p");
    }

    #[test]
    fn reparte_sesiones_por_proyecto_suma_worktrees_y_no_mezcla_prefijos() {
        let ps = [
            proj("agcia", wsl("/home/u/agcia")),
            proj("otro", wsl("/home/u/agcia-web")),
            proj(
                "win",
                Root::Local {
                    path: r"C:\Users\u\dev\app".into(),
                },
            ),
            proj("vacio", wsl("/home/u/vacio")),
        ];
        let d = UsageData {
            sessions: vec![
                sess("-home-u-agcia", "a1", 5_000, 60_000),
                sess("-home-u-agcia", "a2", 9_000, 120_000),
                sess(
                    "-home-u-agcia--claude-worktrees-agent-x1",
                    "w1",
                    7_000,
                    30_000,
                ), // worktree de agcia
                sess("-home-u-agcia-web", "b1", 8_000, 10_000), // NO es de agcia aunque comparta prefijo
                sess("-mnt-c-Users-u-dev-app", "c1", 6_000, 5_000),
                sess("-home-u-otra", "z", 4_000, 1),
            ],
            ..Default::default()
        };
        let w = build(&ps, &d, vec![], vec![], 0);
        let by = |n: &str| w.rows.iter().find(|r| r.name == n).unwrap();
        assert_eq!((by("agcia").sessions, by("agcia").active_ms), (3, 210_000));
        assert_eq!(
            by("agcia")
                .last
                .iter()
                .map(|s| s.end_ms)
                .collect::<Vec<_>>(),
            [9_000, 7_000, 5_000]
        );
        assert_eq!((by("otro").sessions, by("otro").active_ms), (1, 10_000));
        assert_eq!((by("win").sessions, by("vacio").sessions), (1, 0));
        // orden: con actividad primero, por la más reciente; luego el resto
        assert_eq!(
            w.rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
            ["agcia", "otro", "win", "vacio"]
        );
    }

    #[test]
    fn solo_las_cinco_ultimas_pero_cuenta_todas() {
        let ps = [proj("p", wsl("/p"))];
        let d = UsageData {
            sessions: (1..=8)
                .map(|i| sess("-p", &format!("s{i}"), i * 1000, 60_000))
                .collect(),
            ..Default::default()
        };
        let w = build(&ps, &d, vec![], vec![], 0);
        assert_eq!(
            (
                w.rows[0].sessions,
                w.rows[0].last.len(),
                w.rows[0].active_ms
            ),
            (8, 5, 480_000)
        );
        assert_eq!(w.rows[0].last[0].end_ms, 8_000);
    }

    #[test]
    fn nombres_ambiguos_no_reparten_sesiones() {
        // /a/b-c y /a/b/c se codifican igual
        let ps = [
            proj("uno", wsl("/a/b-c")),
            proj("dos", wsl("/a/b/c")),
            proj("tres", wsl("/a/b-c")),
        ];
        let mut d = UsageData {
            sessions: vec![sess("-a-b-c", "s", 1000, 1)],
            ..Default::default()
        };
        let w = build(&ps, &d, vec![], vec![], 0);
        assert!(w.rows.iter().all(|r| r.ambiguous && r.sessions == 0));
        // la misma carpeta abierta dos veces NO es ambigua: ambas ven las sesiones
        let ps = [proj("x", wsl("/a/b")), proj("y", wsl("/a/b"))];
        d.sessions = vec![sess("-a-b", "s", 1000, 1)];
        let w = build(&ps, &d, vec![], vec![], 0);
        assert!(w.rows.iter().all(|r| !r.ambiguous && r.sessions == 1));
    }

    #[test]
    fn windows_no_distingue_mayusculas_incluye_codex_opencode_y_excluye_otros() {
        let ps = [proj(
            "w",
            Root::Local {
                path: r"C:\Users\U\Dev".into(),
            },
        )];
        let mut codex = sess("-mnt-c-Users-U-Dev", "x", 2000, 1);
        codex.agent = "codex".into();
        let mut opencode = sess("-mnt-c-Users-U-Dev", "o", 3000, 1);
        opencode.agent = "opencode".into();
        let mut other = sess("-mnt-c-Users-U-Dev", "g", 4000, 1);
        other.agent = "gemini".into();
        let d = UsageData {
            sessions: vec![
                sess("-mnt-c-users-u-dev", "a", 1000, 1),
                codex,
                opencode,
                other,
            ],
            ..Default::default()
        };
        assert_eq!(build(&ps, &d, vec![], vec![], 0).rows[0].sessions, 3);
    }

    #[test]
    fn rama_commits_y_stories_van_en_el_orden_de_los_proyectos_y_degradan() {
        let ps = [proj("a", wsl("/a")), proj("b", wsl("/b"))];
        let g = WorkRepo {
            root: "/a".into(),
            state: "ok".into(),
            branch: "main".into(),
            commits: 2,
            subjects: vec!["x".into(), "y".into()],
            ..Default::default()
        };
        let st = agf::parse("**Feature activa:** f\n**Fase:** implementacion\n\n| # | Story | Estado |\n|---|---|---|\n| 1 | a | completada |\n| 2 | b | pendiente |\n| 3 | c | en-progreso |\n| 4 | d | bloqueada |\n| 5 | e | completada |\n");
        let w = build(
            &ps,
            &UsageData::default(),
            vec![Some(g.clone()), None],
            vec![st, None],
            0,
        );
        let a = w.rows.iter().find(|r| r.name == "a").unwrap();
        let b = w.rows.iter().find(|r| r.name == "b").unwrap();
        assert_eq!(a.repo.as_ref(), Some(&g));
        let s = &a.stories.as_ref().unwrap().stories;
        assert_eq!(
            (s.pendiente, s.en_progreso, s.completada, s.bloqueada),
            (1, 1, 2, 1)
        );
        assert!(b.repo.is_none() && b.stories.is_none() && b.sessions == 0);
    }

    #[test]
    fn hora_local_con_desfase() {
        // 2026-03-10T05:00:00Z en UTC-5 = 00:00 del 10 mar
        assert_eq!(fmt_time(1_773_118_800_000 + 60_000, -300), "10 mar 00:01");
        assert_eq!(fmt_time(1_773_118_800_000 - 60_000, -300), "9 mar 23:59");
        assert_eq!(fmt_time(1_773_118_800_000, 0), "10 mar 05:00");
    }
}
