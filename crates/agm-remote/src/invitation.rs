//! La invitación se genera en memoria y se dibuja en la consola o en Desktop.
use crate::protocol::{self, Protocol};
use agm_proto::remote::Event;
use http::HeaderMap;
use qrcode::{render::unicode::Dense1x2, Color, QrCode};
use serde::Serialize;
use std::{
    io::{self, IsTerminal, Write},
    net::SocketAddr,
};

const HTTPS: &str = "https://";
const CLEAR: &str = "\x1b[2J\x1b[H";
const COLORS: &str = "\x1b[0;38;2;0;0;0;48;2;255;255;255m";
const RESET: &str = "\x1b[0m";

pub struct Origin(String);

impl Origin {
    // No pasar por un analizador de URL que pueda normalizar el literal.
    pub fn parse(value: String) -> Option<Self> {
        let host = value.strip_prefix(HTTPS)?;
        let (pc, network) = host.strip_suffix(".ts.net")?.split_once('.')?;
        let label = |s: &str| {
            (1..=63).contains(&s.len())
                && !s.starts_with('-')
                && !s.ends_with('-')
                && s.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        };
        (label(pc) && label(network)).then_some(Self(value))
    }

    pub fn matches(&self, headers: &HeaderMap) -> bool {
        protocol::single(headers, "host") == Some(&self.0[HTTPS.len()..])
    }

    pub fn event(&self, auth: &Protocol) -> io::Result<Event> {
        let invitation = Invitation::new(self, auth);
        let code = invitation.code()?;
        let width = code.width();
        let side = width + 8;
        let rows = (0..side)
            .map(|y| {
                (0..side)
                    .map(|x| match (x.checked_sub(4), y.checked_sub(4)) {
                        (Some(x), Some(y))
                            if x < width && y < width && code[(x, y)] == Color::Dark =>
                        {
                            '1'
                        }
                        _ => '0',
                    })
                    .collect()
            })
            .collect();
        if auth.secret_expired() {
            return Err(io::Error::other("Invitación vencida"));
        }
        Ok(Event::Invitation {
            project_id: invitation.project_id.to_owned(),
            server: invitation.server_fingerprint,
            rows,
            seconds: protocol::PAIRING_SECONDS,
        })
    }

    fn require_terminal() -> io::Result<()> {
        if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
            return Err(io::Error::other("Se requiere una terminal privada"));
        }
        Ok(())
    }

    pub fn defer(&self, addr: SocketAddr) -> io::Result<()> {
        Self::require_terminal()?;
        writeln!(
            io::stdout(),
            "url=http://{addr}\norigin={}\ndeferred",
            self.0
        )
    }

    pub fn show(&self, auth: &Protocol, addr: SocketAddr) -> io::Result<Screen> {
        Self::require_terminal()?;
        let invitation = Invitation::new(self, auth);
        let qr = invitation.render()?;
        if auth.secret_expired() {
            return Err(io::Error::other("Invitación vencida"));
        }
        let screen = Screen;
        let mut out = io::stdout().lock();
        writeln!(out, "\x1b[?1049h{CLEAR}url=http://{addr}")?;
        writeln!(out, "{}", self.destination(auth))?;
        writeln!(out, "expires_at={}\nqr_begin", invitation.expires_at)?;
        for row in qr.lines() {
            writeln!(out, "{COLORS}{row}{RESET}")?;
        }
        writeln!(out, "qr_end")?;
        writeln!(
            out,
            "Verifica el origen antes de enviar el secreto y la huella del PC tras el alta. Usa revoke para revocar o quit para salir."
        )?;
        Ok(screen)
    }

    fn destination(&self, auth: &Protocol) -> String {
        format!(
            "origin={}\nproject_id={}\nserver_fingerprint={}",
            self.0,
            auth.project_id(),
            auth.server_fingerprint()
        )
    }

    pub fn consent(&self, auth: &Protocol) -> String {
        format!(
            "{CLEAR}{}\npermission={}\nCoteja la huella del cliente, el proyecto y los permisos antes de usar approve ID. En caso de duda, usa revoke o quit.\n",
            self.destination(auth),
            auth.permissions()
        )
    }
}

#[derive(Serialize)]
struct Invitation<'a> {
    v: u8,
    origin: &'a str,
    project_id: &'a str,
    server_fingerprint: String,
    expires_at: String,
    secret: &'a str,
}

impl<'a> Invitation<'a> {
    fn new(origin: &'a Origin, auth: &'a Protocol) -> Self {
        Self {
            v: 1,
            origin: &origin.0,
            project_id: auth.project_id(),
            server_fingerprint: auth.server_fingerprint(),
            expires_at: auth.secret_expires_at(),
            secret: auth.secret(),
        }
    }

    fn render(&self) -> io::Result<String> {
        Ok(self.code()?.render::<Dense1x2>().quiet_zone(true).build())
    }

    fn code(&self) -> io::Result<QrCode> {
        let payload = serde_json::to_vec(self)?;
        QrCode::new(payload).map_err(|_| io::Error::other("No se pudo generar el QR"))
    }
}

// Usar la pantalla alternativa evita que el QR pase al historial de la terminal.
pub struct Screen;

impl Drop for Screen {
    fn drop(&mut self) {
        let _ = write!(io::stdout(), "{RESET}{CLEAR}\x1b[?1049l");
        let _ = io::stdout().flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_magic_dns_origin_without_normalization() {
        for origin in [
            "https://1.a.ts.net",
            "https://mi-pc2.red-3.ts.net",
            &format!("https://{0}.{0}.ts.net", "x".repeat(63)),
        ] {
            assert_eq!(Origin::parse(origin.into()).unwrap().0, origin);
        }
        for origin in [
            "",
            "http://pc.red.ts.net",
            "HTTPS://pc.red.ts.net",
            " https://pc.red.ts.net",
            "https://pc.red.ts.net\n",
            "https://pc.red.ts.net ",
            "https://pc.red.ts.net.",
            "https://pc.red.ts.net:443",
            "https://pc.red.ts.net/",
            "https://pc.red.ts.net/path",
            "https://pc.red.ts.net?query",
            "https://pc.red.ts.net#fragment",
            "https://usr:pwd@pc.red.ts.net",
            "https://PC.red.ts.net",
            "https://pc.RED.ts.net",
            "https://pc.réd.ts.net",
            "https://p%63.red.ts.net",
            "https://pc.red_.ts.net",
            "https://pc.ts.net",
            "https://pc.a.red.ts.net",
            "https://.red.ts.net",
            "https://pc..ts.net",
            "https://-pc.red.ts.net",
            "https://pc-.red.ts.net",
            "https://pc.red-.ts.net",
            "https://pc.-red.ts.net",
            &format!("https://{}.r.ts.net", "x".repeat(64)),
            &format!("https://pc.{}.ts.net", "x".repeat(64)),
        ] {
            assert!(Origin::parse(origin.into()).is_none(), "{origin:?}");
        }
    }

    #[test]
    fn invitation_has_only_six_fields_and_consent_has_no_secret() {
        let auth = Protocol::new();
        let origin = Origin::parse("https://pc.red.ts.net".into()).unwrap();
        let invitation = Invitation::new(&origin, &auth);
        let data = serde_json::to_value(&invitation).unwrap();
        assert_eq!(data.as_object().unwrap().len(), 6);
        assert_eq!(data["v"], 1);
        assert_eq!(data["origin"], "https://pc.red.ts.net");
        assert_eq!(data["project_id"], auth.project_id());
        assert_eq!(data["server_fingerprint"], auth.server_fingerprint());
        assert_eq!(data["expires_at"], auth.secret_expires_at());
        assert!(data["secret"] == auth.secret());

        let consent = origin.consent(&auth);
        assert!(consent.contains("origin=https://pc.red.ts.net"));
        assert!(consent.contains(&format!("project_id={}", auth.project_id())));
        assert!(consent.contains(&format!("server_fingerprint={}", auth.server_fingerprint())));
        assert!(consent.contains("permission=read"));
        assert!(!consent.contains(auth.secret()));
    }

    #[test]
    fn maximum_origin_renders_with_four_white_modules_and_no_plaintext() {
        let auth = Protocol::new();
        let origin = Origin::parse(format!("https://{0}.{0}.ts.net", "x".repeat(63))).unwrap();
        let invitation = Invitation::new(&origin, &auth);
        let qr = invitation.render().unwrap();
        let rows: Vec<_> = qr.lines().collect();
        let width = rows[0].chars().count();
        assert_eq!(rows.len(), width.div_ceil(2));
        for (i, row) in rows.iter().enumerate() {
            assert_eq!(row.chars().count(), width);
            assert!(row.starts_with("    ") && row.ends_with("    "));
            assert!(row.chars().all(|c| matches!(c, ' ' | '▀' | '▄' | '█')));
            if i < 2 || i >= rows.len() - 2 {
                assert!(row.trim().is_empty());
            }
        }
        assert!(rows[2].starts_with("    █"));
    }

    #[test]
    fn rendering_error_omits_payload() {
        let auth = Protocol::new();
        let origin = Origin::parse("https://pc.red.ts.net".into()).unwrap();
        let mut invitation = Invitation::new(&origin, &auth);
        let oversized = "x".repeat(4096);
        invitation.project_id = &oversized;
        let Err(error) = invitation.render() else {
            panic!("QR demasiado grande")
        };
        assert!(!error.to_string().contains(auth.secret()));
    }

    #[test]
    fn desktop_rows_encode_the_same_invitation_with_four_white_modules() {
        let auth = Protocol::new();
        let origin = Origin::parse("https://pc.red.ts.net".into()).unwrap();
        let event = origin.event(&auth).unwrap();
        assert!(!serde_json::to_string(&event)
            .unwrap()
            .contains(auth.secret()));
        let Event::Invitation {
            project_id,
            server,
            rows,
            seconds,
        } = event
        else {
            panic!("se esperaba la invitación")
        };
        assert_eq!(project_id, auth.project_id());
        assert_eq!(server, auth.server_fingerprint());
        assert_eq!(seconds, 60);
        let grid = Invitation::new(&origin, &auth).code().unwrap();
        assert_eq!(rows.len(), grid.width() + 8);
        for (y, row) in rows.iter().enumerate() {
            assert_eq!(row.len(), rows.len());
            for (x, bit) in row.bytes().enumerate() {
                let inside = 4..grid.width() + 4;
                let dark = inside.contains(&x)
                    && inside.contains(&y)
                    && grid[(x - 4, y - 4)] == Color::Dark;
                assert_eq!(bit, if dark { b'1' } else { b'0' });
            }
        }
    }
}
