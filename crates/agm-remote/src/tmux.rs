//! FR-130. Una única lectura, sin shell ni inspección de paneles.
use agm_core::wsl::encode_cwd;
use agm_git::proc::command;
use std::{collections::HashSet, process::Stdio, time::Duration};
use tokio::{io::AsyncReadExt, process::Command, time::timeout};

const MAX_OUTPUT: usize = 1024 * 1024;
const MAX_SESSIONS: usize = 1024;
const FORMAT: &str = "#{pid}|#{session_id}|#{n:@agm_cwd}|#{@agm_cwd}";

pub struct Source {
    socket: String,
    cwd: String,
}

impl Source {
    pub fn new(socket: String, project: &str) -> Self {
        Self {
            socket,
            cwd: encode_cwd(project),
        }
    }

    pub async fn sessions(&self) -> Result<Vec<String>, ()> {
        timeout(Duration::from_secs(2), self.list())
            .await
            .map_err(|_| ())?
    }

    async fn list(&self) -> Result<Vec<String>, ()> {
        let mut child = Command::from(command("tmux"))
            .args(["-L", &self.socket, "list-sessions", "-F", FORMAT])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|_| ())?;
        let mut bytes = Vec::new();
        child
            .stdout
            .take()
            .ok_or(())?
            .take((MAX_OUTPUT + 1) as u64)
            .read_to_end(&mut bytes)
            .await
            .map_err(|_| ())?;
        if bytes.len() > MAX_OUTPUT || !child.wait().await.map_err(|_| ())?.success() {
            return Err(());
        }
        parse(std::str::from_utf8(&bytes).map_err(|_| ())?, &self.cwd)
    }
}

// El PID distingue reinicios del servidor. Validar la longitud en bytes antes de aceptar
// cualquier fila evita que un salto de línea en una marca ajena simule otra sesión.
fn parse(output: &str, expected: &str) -> Result<Vec<String>, ()> {
    let mut seen = HashSet::new();
    let mut sessions = Vec::new();
    if !output.is_empty() && !output.ends_with('\n') {
        return Err(());
    }
    for row in output.split_terminator('\n') {
        let mut fields = row.splitn(4, '|');
        let pid = fields.next().ok_or(())?.parse::<u32>().map_err(|_| ())?;
        let id = fields
            .next()
            .and_then(|s| s.strip_prefix('$'))
            .ok_or(())?
            .parse::<u32>()
            .map_err(|_| ())?;
        let size = fields.next().ok_or(())?.parse::<usize>().map_err(|_| ())?;
        let cwd = fields.next().ok_or(())?;
        if pid == 0 || !seen.insert((pid, id)) || size != cwd.len() {
            return Err(());
        }
        if !cwd.is_empty() && cwd == expected {
            if sessions.len() >= MAX_SESSIONS {
                return Err(());
            }
            sessions.push(format!("{pid}:${id}"));
        }
    }
    Ok(sessions)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_exact_marked_sessions() {
        let rows = "12|$1|7|/tmp/ñ\n12|$2|8|/tmp/ña\n12|$3|0|\n";
        assert_eq!(parse(rows, "/tmp/ñ").unwrap(), ["12:$1"]);
        assert!(parse(rows, "/tmp").unwrap().is_empty());
        let source = Source::new("test".into(), "/x|$");
        assert_eq!(
            parse("99|$0|12|hex:2f787c24\n", &source.cwd).unwrap(),
            ["99:$0"]
        );
    }

    #[test]
    fn fail_entire_snapshot_on_truncation_or_bad_framing() {
        for tail in [
            "12|$2|6|/tmp/a",
            "12|$2|7|/tmp/a\n",
            "12|$1|6|/tmp/a\n",
            "12|$2|13|/x\n12|$3|6|/tmp/a\n",
            "12|bad|0|\n",
        ] {
            assert!(parse(&format!("12|$1|6|/tmp/a\n{tail}"), "/tmp/a").is_err());
        }
    }

    #[test]
    fn session_limit_never_returns_a_partial_list() {
        let rows: String = (0..=MAX_SESSIONS)
            .map(|id| format!("11|${id}|2|/x\n"))
            .collect();
        assert!(parse(&rows, "/x").is_err());
    }
}
