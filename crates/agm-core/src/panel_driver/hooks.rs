//! Estado por proveedor (FR-120). La configuración, la capacidad del helper y los eventos
//! recibidos son observaciones independientes. Nunca guardamos la trama en el diagnóstico.
use super::{Link, PanelStatus};
use crate::claude::AgentId;
use crate::helper_install::HelperReport;
use std::time::{Duration, Instant};

pub const AGENTS: [AgentId; 5] = [
    AgentId::Claude,
    AgentId::Antigravity,
    AgentId::Codex,
    AgentId::Gemini,
    AgentId::OpenCode,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HooksState {
    /// Aún no se comprobó o no fue posible leer la configuración.
    #[default]
    Unknown,
    Installed,
    Missing,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Provider {
    configured: HooksState,
    supported: bool,
    observed: bool,
    last_event_ms: Option<u64>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct AgentHooks([Provider; AGENTS.len()]);

impl AgentHooks {
    pub fn from_config(states: impl IntoIterator<Item = (AgentId, HooksState)>) -> Self {
        let mut agents = Self::default();
        for (agent, state) in states {
            agents.0[agent as usize].configured = state;
        }
        agents
    }

    pub fn configured(&self, agent: AgentId) -> HooksState {
        self.0[agent as usize].configured
    }

    pub fn set_support(&mut self, agent: AgentId, supported: bool) {
        self.0[agent as usize].supported = supported;
    }

    fn summary(&self) -> HooksState {
        if self
            .0
            .iter()
            .any(|p| p.observed || p.configured == HooksState::Installed)
        {
            HooksState::Installed
        } else if self.0.iter().all(|p| p.configured == HooksState::Missing) {
            HooksState::Missing
        } else {
            HooksState::Unknown
        }
    }
}

impl PanelStatus {
    pub fn configured(&self, agent: AgentId) -> HooksState {
        self.agents.configured(agent)
    }

    /// Hora de recepción en esta ventana, en ms Unix. No depende de que la sesión siga abierta.
    pub fn last_event_ms(&self, agent: AgentId) -> Option<u64> {
        self.agents.0[agent as usize].last_event_ms
    }

    /// Una configuración personalizada también se reconoce al observar un evento durante esta conexión.
    pub fn hooks_available(&self, agent: AgentId) -> bool {
        let p = &self.agents.0[agent as usize];
        matches!(
            self.link,
            Link::Up {
                hooks: true,
                busy: false
            }
        ) && p.supported
            && (p.observed || p.configured == HooksState::Installed)
    }

    pub(super) fn connect(&mut self, hooks: bool, busy: bool, report: Option<&HelperReport>) {
        self.link = Link::Up { hooks, busy };
        for agent in AGENTS {
            self.agents
                .set_support(agent, report.is_some_and(|r| r.agent(agent).events));
        }
    }

    pub(super) fn disconnect(&mut self, why: String) {
        self.link = Link::Down(why);
        for p in &mut self.agents.0 {
            p.observed = false;
            p.supported = false;
        }
        self.hooks = self.agents.summary();
    }

    pub(super) fn note_event(&mut self, agent: AgentId, now: u64) {
        let p = &mut self.agents.0[agent as usize];
        p.last_event_ms = Some(now);
        p.observed = true;
        self.hooks = HooksState::Installed;
    }

    pub(super) fn checked(&mut self, config: AgentHooks) -> bool {
        let prev = self.agents;
        for (p, new) in self.agents.0.iter_mut().zip(config.0) {
            if p.configured == HooksState::Installed && new.configured != HooksState::Installed {
                p.observed = false;
            }
            p.configured = new.configured;
        }
        self.hooks = self.agents.summary();
        prev != self.agents
    }
}

// Una sola consulta a la distro. Solo salen cinco caracteres, en el orden de AGENTS.
// Se comprueban los comandos que escribe install-hooks, sin confundir una marca suelta
// ni una configuración ajena en el mismo fichero con un hook de este proveedor.
const CHECK: &str = r#"probe() {
    if [ ! -e "$1" ]; then printf '-'; return; fi
    if [ ! -f "$1" ] || [ ! -r "$1" ]; then printf '?'; return; fi
    file="$1"
    shift
    for pattern do
        grep -Eqs -- "$pattern" "$file"
        case $? in 0) ;; 1) printf '-'; return;; *) printf '?'; return;; esac
    done
    printf '+'
}
probe "${1:-${CLAUDE_CONFIG_DIR:-$HOME/.claude}/settings.json}" '"command"[[:space:]]*:[[:space:]]*".* hook [A-Za-z]+ # agm-managed"'
if [ -n "$1" ]; then printf '%s' '----'; exit; fi
probe "$HOME/.gemini/config/hooks.json" '"command"[[:space:]]*:[[:space:]]*".* hook --agent antigravity [A-Za-z]+ # agm-managed"'
probe "$HOME/.codex/config.toml" "^[[:space:]]*notify[[:space:]]*=[[:space:]]*\[([\"']).+\1, *\"hook\", *\"--agent\", *\"codex\"(, *\"notify\")?\] *# agm-managed"
probe "$HOME/.gemini/settings.json" '"command"[[:space:]]*:[[:space:]]*".* hook --agent gemini [A-Za-z]+ # agm-managed"'
probe "$HOME/.config/opencode/plugins/agcia-hooks.js" '^// agm-managed$' '"hook", *"--agent", *"opencode"'
"#;

fn read_states(out: &str) -> AgentHooks {
    let raw = out.trim();
    if raw.len() != AGENTS.len() || !raw.bytes().all(|b| matches!(b, b'+' | b'-' | b'?')) {
        return AgentHooks::default();
    }
    AgentHooks::from_config(AGENTS.into_iter().zip(raw.bytes().map(|b| match b {
        b'+' => HooksState::Installed,
        b'-' => HooksState::Missing,
        _ => HooksState::Unknown,
    })))
}

/// Comprueba las cinco configuraciones por WSL con un plazo total de 8 segundos.
/// `AGM_HOOKS_SETTINGS` aísla la prueba en un solo fichero de Claude.
pub fn check_hooks_installed(distro: &str) -> AgentHooks {
    let mut cmd = crate::wsl::exec_command(distro, &["sh", "-c", CHECK, "sh"]);
    #[cfg(feature = "test-hooks")]
    if let Ok(p) = std::env::var("AGM_HOOKS_SETTINGS") {
        if !p.starts_with('/')
            || !p
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "/._-".contains(c))
        {
            return AgentHooks::default();
        }
        cmd.arg(p);
    }
    run_check(&mut cmd)
}

fn run_check(cmd: &mut std::process::Command) -> AgentHooks {
    use std::io::Read;
    use std::process::Stdio;
    let Ok(mut c) = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .stdin(Stdio::null())
        .spawn()
    else {
        return AgentHooks::default();
    };
    let t0 = Instant::now();
    loop {
        match c.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(_)) => return AgentHooks::default(),
            Ok(None) if t0.elapsed() < Duration::from_secs(8) => {
                std::thread::sleep(Duration::from_millis(20))
            }
            _ => {
                let _ = c.kill();
                let _ = c.wait();
                return AgentHooks::default();
            }
        }
    }
    let mut out = String::new();
    if let Some(mut o) = c.stdout.take() {
        let _ = o.read_to_string(&mut out);
    }
    read_states(&out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use agm_proto::{FEATURE_CLAUDE_EVENTS, FEATURE_CODEX_EVENTS};

    #[test]
    fn lectura_incompleta_o_invalida_no_afirma_cobertura() {
        for bad in ["", "++++", "++++++", "+x--?", "mensaje\n+----"] {
            assert_eq!(read_states(bad), AgentHooks::default());
        }
        let partial = read_states("?-+--\r\n");
        assert_eq!(partial.configured(AgentId::Claude), HooksState::Unknown);
        assert_eq!(partial.configured(AgentId::Codex), HooksState::Installed);
        assert_eq!(partial.configured(AgentId::Gemini), HooksState::Missing);
    }

    #[cfg(unix)]
    #[test]
    fn una_configuracion_a_la_vez_y_solo_cinco_marcas_por_stdout() {
        use std::process::Command;
        let files = [
            (
                AgentId::Claude,
                ".claude/settings.json",
                r#"{"hooks":{"Stop":[{"hooks":[{"command":"'/tmp/agm-helper' hook Stop # agm-managed"}]}]}}"#,
            ),
            (
                AgentId::Antigravity,
                ".gemini/config/hooks.json",
                r#"{"agcia":{"Stop":[{"command":"'/tmp/agm-helper' hook --agent antigravity Stop # agm-managed"}]}}"#,
            ),
            (
                AgentId::Codex,
                ".codex/config.toml",
                r#"notify = ['/tmp/qa "176"/agm-helper', "hook", "--agent", "codex", "notify"] # agm-managed"#,
            ),
            (
                AgentId::Gemini,
                ".gemini/settings.json",
                r#"{"hooks":{"BeforeTool":[{"hooks":[{"command":"'/tmp/agm-helper' hook --agent gemini BeforeTool # agm-managed"}]}]}}"#,
            ),
            (
                AgentId::OpenCode,
                ".config/opencode/plugins/agcia-hooks.js",
                r#"// agm-managed
export const AgciaHooks = () => spawnSync(HELPER, ["hook", "--agent", "opencode", type]);"#,
            ),
        ];
        for (active, path, body) in files {
            let home = tempfile::tempdir().unwrap();
            let file = home.path().join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            let check = || {
                let mut cmd = Command::new("sh");
                cmd.args(["-c", CHECK, "sh"])
                    .env_remove("CLAUDE_CONFIG_DIR")
                    .env("HOME", home.path());
                cmd
            };
            std::fs::write(&file, "// agm-managed\ntexto privado # agm-managed").unwrap();
            assert_eq!(run_check(&mut check()).summary(), HooksState::Missing);
            std::fs::write(&file, body).unwrap();
            let out = check().output().unwrap();
            assert!(out.status.success() && out.stderr.is_empty());
            assert_eq!(out.stdout.len(), AGENTS.len());
            let states = read_states(std::str::from_utf8(&out.stdout).unwrap());
            for agent in AGENTS {
                let expected = if agent == active {
                    HooksState::Installed
                } else {
                    HooksState::Missing
                };
                assert_eq!(states.configured(agent), expected, "{active:?}, {agent:?}");
            }

            // La ruta aislada solo revisa Claude, aunque el HOME tenga otros agentes instalados.
            let isolated = home.path().join("otro archivo.json");
            std::fs::write(&isolated, files[0].2).unwrap();
            assert_eq!(run_check(check().arg(&isolated)), read_states("+----"));
        }
    }

    #[test]
    fn configuracion_capacidades_y_ultimo_evento_son_independientes() {
        let mut panel = PanelStatus {
            link: Link::Connecting,
            hooks: HooksState::Unknown,
            agents: AgentHooks::default(),
        };
        let report = HelperReport {
            features: vec![FEATURE_CLAUDE_EVENTS.into(), FEATURE_CODEX_EVENTS.into()],
            ..Default::default()
        };
        panel.checked(read_states("+--+-"));
        panel.connect(true, false, Some(&report));
        assert!(panel.hooks_available(AgentId::Claude));
        assert!(!panel.hooks_available(AgentId::Gemini)); // falta soporte
        assert!(!panel.hooks_available(AgentId::Codex)); // falta configuración
        panel.note_event(AgentId::Codex, 100);
        assert!(panel.hooks_available(AgentId::Codex));
        assert_eq!(panel.configured(AgentId::Codex), HooksState::Missing);
        panel.note_event(AgentId::Claude, 101);
        panel.note_event(AgentId::Codex, 108);
        panel.checked(read_states("-----"));
        assert!(!panel.hooks_available(AgentId::Claude)); // se desinstaló
        panel.disconnect("desconectado".into());
        panel.connect(true, false, Some(&report));
        assert!(AGENTS
            .into_iter()
            .all(|agent| !panel.hooks_available(agent)));
        assert_eq!(panel.last_event_ms(AgentId::Claude), Some(101));
        assert_eq!(panel.last_event_ms(AgentId::Codex), Some(108));
        assert_eq!(panel.last_event_ms(AgentId::Gemini), None);
        panel.checked(read_states("+----"));
        panel.connect(false, true, Some(&report));
        assert!(!panel.hooks_available(AgentId::Claude));
        panel.connect(true, false, Some(&HelperReport::default()));
        assert!(!panel.hooks_available(AgentId::Claude));
    }
}
