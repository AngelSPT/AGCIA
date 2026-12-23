//! Una sesión de Remote pertenece al panel que la abrió. No hay servicio global.
//! Los hijos, las tuberías y las esperas viven exclusivamente en el worker.
mod transport;

use agm_proto::remote::{Control, Event, Start};
use serde_json::Value;
use std::{
    net::IpAddr,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender, TryRecvError},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};
use transport::{Children, System, Transport};

#[derive(Clone, PartialEq, Eq)]
pub struct Phone {
    pub name: String,
    id: String,
    ips: Vec<IpAddr>,
}

#[derive(Clone)]
pub struct Network {
    pub origin: String,
    pub phones: Vec<Phone>,
}

/// Consentimiento del PC. Compartir texto y recordar el par requieren envío.
#[derive(Clone, Copy, Default)]
pub struct Limits {
    pub submit: bool,
    pub decide: bool,
    pub share_answer: bool,
    pub remember: bool,
}

const NO_DEVICE: &str =
    "No hay teléfonos Android conectados a Tailscale. Conecta el teléfono y vuelve a buscar.";
const OCCUPIED: &str = "Tailscale Serve ya tiene una configuración. Remote no la ha modificado.";
const LOST: &str =
    "No se pudo mantener la conexión privada. Comprueba Tailscale y el ayudante de WSL.";
const HELPER: &str = "No se pudo iniciar Remote. Actualiza el ayudante de WSL y, si habilitas acciones, comprueba Codex 0.180.0 en ~/.local/bin.";
const CLOSED: &str = "La sesión de AGCIA Remote se ha cerrado.";

fn magic_dns(name: &str) -> Option<String> {
    let host = name.strip_suffix('.').unwrap_or(name);
    let (pc, net) = host.strip_suffix(".ts.net")?.split_once('.')?;
    [pc, net]
        .iter()
        .all(|part| {
            (1..=63).contains(&part.len())
                && !part.starts_with('-')
                && !part.ends_with('-')
                && part
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
        })
        .then(|| format!("https://{host}"))
}

fn tail_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.octets()[0] == 100 && (64..128).contains(&ip.octets()[1]),
        IpAddr::V6(ip) => ip.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0],
    }
}

fn phone(peer: &Value) -> Option<Phone> {
    if peer["OS"] != "android" || peer["Online"] != true || peer["Expired"] == true {
        return None;
    }
    let id = peer["ID"].as_str()?.to_owned();
    let name = peer["HostName"].as_str()?.trim();
    if id.is_empty()
        || id.len() > 256
        || id.chars().any(char::is_control)
        || name.is_empty()
        || name.len() > 128
        || name.chars().any(|c| {
            c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
    {
        return None;
    }
    let mut ips = peer["TailscaleIPs"]
        .as_array()?
        .iter()
        .map(|v| v.as_str()?.parse::<IpAddr>().ok())
        .collect::<Option<Vec<_>>>()?;
    ips.sort();
    if !(1..=2).contains(&ips.len())
        || !ips.iter().copied().all(tail_ip)
        || (ips.len() == 2 && ips[0].is_ipv4() == ips[1].is_ipv4())
    {
        return None;
    }
    Some(Phone {
        name: format!("{name} · {}", ips[0]),
        id,
        ips,
    })
}

fn parse_network(value: &Value) -> Result<Network, String> {
    if value["BackendState"] != "Running" {
        return Err("Conecta Tailscale en el PC y vuelve a buscar.".into());
    }
    let origin = value["Self"]["DNSName"]
        .as_str()
        .and_then(magic_dns)
        .ok_or("Falta el nombre HTTPS del PC en MagicDNS.")?;
    let mut phones: Vec<_> = value["Peer"]
        .as_object()
        .ok_or(NO_DEVICE)?
        .values()
        .filter_map(phone)
        .collect();
    phones.sort_by(|a, b| a.name.cmp(&b.name));
    if phones.is_empty() {
        return Err(NO_DEVICE.into());
    }
    Ok(Network { origin, phones })
}

/// Solo para el ejecutor de fondo. Consultar no inicia Serve ni escucha en red.
pub fn discover() -> Result<Network, String> {
    parse_network(&System.status()?)
}

pub struct Session {
    commands: SyncSender<Control>,
    events: Receiver<Result<Event, String>>,
    cancel: Arc<AtomicBool>,
}

// El panel puede desaparecer mientras el worker aún está cerrando Serve.
// Reservar la sesión hasta que se hayan liberado ambos procesos.
static ACTIVE: AtomicBool = AtomicBool::new(false);
struct Lease;

impl Lease {
    fn acquire() -> Result<Self, String> {
        ACTIVE
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map(|_| Self)
            .map_err(|_| {
                "Ya hay una sesión de Remote activa o cerrándose. Espera a que termine.".into()
            })
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        ACTIVE.store(false, Ordering::Release);
    }
}

fn valid_distro(distro: &str) -> bool {
    !distro.trim().is_empty() && !distro.starts_with('-') && !distro.chars().any(char::is_control)
}

/// Solo en segundo plano tras confirmar la baja local. No requiere red ni un teléfono conectado.
pub fn forget(distro: &str) -> Result<(), String> {
    if !valid_distro(distro) {
        return Err("Selecciona una distribución de WSL válida.".into());
    }
    let _lease = Lease::acquire()?;
    transport::forget(distro)
}

impl Session {
    pub fn start(
        network: &Network,
        index: usize,
        distro: &str,
        project: &str,
        limits: Limits,
    ) -> Result<Self, String> {
        let phone = network.phones.get(index).ok_or(NO_DEVICE)?.clone();
        if limits.share_answer && !limits.submit {
            return Err("Activa el envío de instrucciones para compartir la respuesta.".into());
        }
        if limits.remember && !limits.submit {
            return Err("Activa el envío de instrucciones para recordar el teléfono.".into());
        }
        if !valid_distro(distro)
            || !project.starts_with('/')
            || project.len() > 4096
            || project.chars().any(char::is_control)
        {
            return Err("Selecciona una carpeta de proyecto válida en WSL.".into());
        }
        let lease = Lease::acquire()?;
        let start = Start {
            origin: network.origin.clone(),
            project: project.to_owned(),
            ips: phone.ips.clone(),
            submit: limits.submit,
            decide: limits.decide,
            share_answer: limits.share_answer,
            remember_peer: limits.remember.then(|| phone.id.clone()),
        };
        let (commands, inbox) = mpsc::sync_channel(4);
        let (out, events) = mpsc::sync_channel(64);
        let cancel = Arc::new(AtomicBool::new(false));
        let worker = Worker {
            out,
            inbox,
            cancel: cancel.clone(),
        };
        let distro = distro.to_owned();
        thread::Builder::new()
            .name("agcia-remote".into())
            .spawn(move || {
                let _lease = lease;
                if let Err(reason) = worker.run(&System, &distro, &phone, &start) {
                    let _ = worker.out.try_send(Err(reason));
                }
            })
            .map_err(|_| "No se pudo iniciar el proceso de Remote.")?;
        Ok(Self {
            commands,
            events,
            cancel,
        })
    }

    pub fn send(&self, control: Control) -> Result<(), String> {
        self.commands.try_send(control).map_err(|_| CLOSED.into())
    }

    pub fn poll(&mut self) -> Option<Result<Event, String>> {
        match self.events.try_recv() {
            Ok(event) => Some(event),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(CLOSED.into())),
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

struct Worker {
    out: SyncSender<Result<Event, String>>,
    inbox: Receiver<Control>,
    cancel: Arc<AtomicBool>,
}

impl Worker {
    fn active(&self) -> Result<(), String> {
        if self.cancel.load(Ordering::Acquire) {
            Err(CLOSED.into())
        } else {
            Ok(())
        }
    }

    fn publish(&self, event: Event) -> Result<(), String> {
        self.out.try_send(Ok(event)).map_err(|_| CLOSED.into())
    }

    fn run(
        &self,
        system: &impl Transport,
        distro: &str,
        phone: &Phone,
        start: &Start,
    ) -> Result<(), String> {
        self.active()?;
        let fresh = parse_network(&system.status()?)?;
        if fresh.origin != start.origin || !fresh.phones.contains(phone) {
            return Err("Cambió el equipo o el teléfono. Vuelve a buscar dispositivos.".into());
        }
        if !system.routes()?.as_object().is_some_and(|r| r.is_empty()) {
            return Err(OCCUPIED.into());
        }
        self.active()?;
        let mut children = Children::open(system.helper(distro), start)?;
        let deadline = Instant::now() + Duration::from_secs(12);
        let port = loop {
            self.active()?;
            match children.next()? {
                Some(Event::Ready { port }) if port > 0 => break port,
                Some(_) => return Err(HELPER.into()),
                None if Instant::now() >= deadline => return Err(HELPER.into()),
                None => {}
            }
        };
        system.preflight(start, port, &self.cancel)?;
        self.active()?;
        if !system.routes()?.as_object().is_some_and(|r| r.is_empty()) {
            return Err(OCCUPIED.into());
        }
        self.active()?;
        children.activate(system.serve(port))?;
        let deadline = Instant::now() + Duration::from_secs(7);
        loop {
            self.active()?;
            children.check()?;
            let routes = system.routes()?;
            if transport::our_route(&routes, &start.origin, port) {
                break;
            }
            if !routes.as_object().is_some_and(|r| r.is_empty()) || Instant::now() >= deadline {
                return Err(
                    "No se pudo comprobar la ruta privada. Revisa HTTPS y Serve en Tailscale."
                        .into(),
                );
            }
            thread::sleep(Duration::from_millis(120));
        }
        self.active()?;
        self.publish(Event::Ready { port })?;
        let terminal = self.relay(
            &mut children,
            start.remember_peer.as_deref() == Some(&phone.id),
        );
        // Cerrar el panel justo después de pulsar «Revocar» puede cancelar el
        // bucle antes de leer esa orden. El EOF por sí solo conservaría el alta.
        if terminal.is_err()
            && self
                .inbox
                .try_iter()
                .any(|cmd| matches!(cmd, Control::Revoke))
        {
            let _ = children.send(&Control::Revoke);
        }
        drop(children);
        self.publish(terminal?)
    }

    fn relay(&self, children: &mut Children, consent: bool) -> Result<Event, String> {
        // Sin confirmación en ambos extremos se conserva el tope del piloto temporal.
        let mut deadline = Instant::now() + Duration::from_secs(20 * 60);
        let mut remembered = false;
        loop {
            self.active()?;
            children.check()?;
            if Instant::now() >= deadline {
                return Ok(Event::Expired);
            }
            match self.inbox.try_recv() {
                Ok(Control::Stop) | Err(TryRecvError::Disconnected) => return Ok(Event::Revoked),
                Ok(control) => children.send(&control)?,
                Err(TryRecvError::Empty) => {}
            }
            if let Some(event) = children.next()? {
                match event {
                    Event::Revoked | Event::Expired | Event::Failed => return Ok(event),
                    Event::Remembered { seconds, .. }
                        if !remembered && consent && (1..=8 * 3600).contains(&seconds) =>
                    {
                        // El auxiliar impone el vencimiento exacto. El supervisor
                        // mantiene un límite absoluto que no crece en cada reconexión.
                        deadline += Duration::from_secs(8 * 3600);
                        remembered = true;
                        self.publish(event)?;
                    }
                    Event::Ready { .. } | Event::Remembered { .. } => return Err(LOST.into()),
                    _ => self.publish(event)?,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
