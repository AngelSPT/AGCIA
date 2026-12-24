//! La sesión es de la ventana. El panel y el proyecto usado para elegir WSL son efímeros.
use super::*;
use agm_proto::remote::{Event, Permissions};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Default)]
pub(in crate::tabs) struct Sharing {
    pub(super) permissions: Permissions,
    pub(super) retry: bool,
    pub(super) distro: String,
    pub(super) phone: String,
    pub(super) origin: String,
    pub(super) server: String,
    pub(super) device: String,
    pub(super) state: State,
    pub(super) checked: bool,
    pub(super) confirm: Option<String>,
    pub(super) activity: Option<&'static str>,
    pub(super) last_error: Option<String>,
    session: Option<Session>,
    task: Option<Task<()>>,
    generation: Arc<()>,
    inflight: usize,
}

#[derive(Default)]
pub(super) enum State {
    #[default]
    Off,
    Starting,
    Empty,
    Inviting,
    Scan(Arc<state::Qr>, Instant),
    Pending(String, String, Instant),
    Approving,
    Waiting,
    Connected,
    Retrying,
    Revoking,
    Revoked,
    Paused,
    Failed(String),
}
#[derive(Clone, Copy)]
pub(super) enum Cmd {
    Files,
    Open,
    Screen,
    Input,
    Retry,
    Start,
    Invite,
    Match,
    Approve,
    Pause,
    Ask,
    Cancel,
    Revoke,
}

impl Sharing {
    pub(in crate::tabs) fn connection(&self) -> std::sync::Weak<()> {
        Arc::downgrade(&self.generation)
    }
    pub(super) fn idle(&self) -> bool {
        self.session.is_none() && !matches!(self.state, State::Revoking)
    }
    pub(super) fn status(&self) -> &'static str {
        match self.state {
            State::Off => "Desactivado",
            State::Starting => "Preparando HTTPS privado…",
            State::Empty => "Listo para emparejar",
            State::Inviting => "Generando QR…",
            State::Scan(..) => "Esperando al teléfono",
            State::Pending(..) => "Comprueba las huellas",
            State::Approving => "Guardando vínculo…",
            State::Waiting => "Vinculado · esperando conexión",
            State::Connected => "Conectado",
            State::Retrying => "Esperando a Tailscale",
            State::Revoking => "Revocando acceso…",
            State::Revoked => "Vínculo eliminado",
            State::Paused => "Acceso en pausa",
            State::Failed(_) => "Acceso detenido",
        }
    }
    fn reset_channel(&mut self) {
        self.generation = Arc::new(());
        self.inflight = 0;
        self.checked = false;
        self.activity = None;
        self.last_error = None;
    }
    fn finish(&mut self, state: State) {
        self.reset_channel();
        self.session = None;
        self.confirm = None;
        self.state = state;
    }
    fn send(&mut self, msg: Control) {
        if self.session.as_ref().is_none_or(|s| s.send(msg).is_err()) {
            self.finish(State::Failed(
                "Se interrumpió el canal con WSL. Comprueba el ayudante antes de reactivar.".into(),
            ));
        }
    }
    fn event(&mut self, event: Result<Event, String>) {
        if matches!(self.state, State::Revoking)
            && matches!(&event,Ok(e) if !matches!(e,Event::Revoked|Event::Failed))
        {
            return;
        }
        let invalid = "El ayudante no pudo validar el vínculo. Comprueba la distribución, el teléfono y los permisos originales.";
        match event {
            Ok(Event::Ready { .. }) => self.state = State::Starting,
            Ok(Event::WorkspaceState {
                device,
                server,
                permissions,
                connected,
            }) if self.permissions.includes(permissions)
                && !server.is_empty()
                && (!connected || !device.is_empty()) =>
            {
                self.reset_channel();
                self.server = server;
                self.device = device;
                self.permissions = permissions;
                self.state = if connected {
                    State::Connected
                } else if self.device.is_empty() {
                    State::Empty
                } else {
                    State::Waiting
                };
            }
            Ok(Event::WorkspaceRetry) => {
                self.reset_channel();
                self.state = State::Retrying;
            }
            Ok(Event::Invitation {
                server,
                rows,
                seconds,
                ..
            }) if matches!(self.state, State::Inviting)
                && server == self.server
                && (1..=120).contains(&seconds) =>
            {
                self.state = match state::Qr::from_rows(&rows) {
                    Some(qr) => State::Scan(
                        Arc::new(qr),
                        Instant::now() + Duration::from_secs(seconds.into()),
                    ),
                    None => {
                        self.finish(State::Failed("El ayudante devolvió un QR inválido.".into()));
                        return;
                    }
                };
            }
            Ok(Event::Pending {
                id,
                device,
                seconds,
                ..
            }) if matches!(self.state, State::Scan(..))
                && !device.is_empty()
                && !id.is_empty()
                && (1..=120).contains(&seconds) =>
            {
                self.checked = false;
                self.state = State::Pending(
                    id,
                    device,
                    Instant::now() + Duration::from_secs(seconds.into()),
                );
            }
            Ok(Event::Approved) if matches!(self.state, State::Approving) => {}
            Ok(Event::Revoked) => {
                self.device.clear();
                self.finish(State::Revoked);
            }
            Err(e) => self.finish(State::Failed(e)),
            _ => self.finish(State::Failed(invalid.into())),
        }
    }
    fn current(&self, expires_ms: u64) -> bool {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        matches!(self.state, State::Connected)
            && (now + 1..=now + 5000).contains(&(expires_ms as u128))
    }
}

// Drenar todo el canal acotado antes de tocar una PTY. Si el helper cambió
// de sesión mientras GPUI estaba ocupado, no ejecutar ni una tecla del lote viejo.
fn batch(mut poll: impl FnMut() -> Option<Result<Event, String>>) -> Vec<Result<Event, String>> {
    let mut events = Vec::new();
    for _ in 0..=64 {
        let Some(event) = poll() else { break };
        let end = matches!(
            event,
            Err(_) | Ok(Event::Failed | Event::Revoked | Event::Expired)
        );
        if end
            || matches!(
                event,
                Ok(Event::WorkspaceState { .. } | Event::WorkspaceRetry | Event::Ready { .. })
            )
        {
            events.retain(|e| {
                !matches!(
                    e,
                    Ok(Event::WorkspaceRequest { .. } | Event::WorkspaceCheck { .. })
                )
            });
        }
        if let Ok(Event::WorkspaceCancelled { id }) = &event {
            events.retain(|e| match e {
                Ok(Event::WorkspaceRequest { id: i, .. } | Event::WorkspaceCheck { id: i }) => {
                    i != id
                }
                _ => true,
            });
            continue;
        }
        events.push(event);
        if end {
            break;
        }
    }
    events
}

impl WorkspaceView {
    pub(in crate::tabs) fn pause_sharing(&mut self, cx: &mut Context<Self>) {
        if !self.sharing.idle() && !matches!(self.sharing.state, State::Revoking) {
            self.sharing.finish(State::Paused);
            self.sharing.task = None;
            self.bridge = Default::default();
            cx.notify();
        }
    }
    pub(super) fn sharing_cmd(&mut self, cmd: Cmd, window: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = self.remote.as_ref().filter(|p| p.workspace) else {
            return;
        };
        let s = &mut self.sharing;
        let idle = s.idle();
        match cmd {
            Cmd::Files if idle => s.permissions.files ^= true,
            Cmd::Open if idle => s.permissions.open ^= true,
            Cmd::Screen if idle => {
                s.permissions.screen ^= true;
                if !s.permissions.screen {
                    s.permissions.input = false;
                }
            }
            Cmd::Input if idle && s.permissions.screen => s.permissions.input ^= true,
            Cmd::Retry if idle => s.retry ^= true,
            Cmd::Start if idle => {
                let (Some(project), Discovery::Loaded(network), Some(index)) =
                    (&panel.project, &panel.discovery, panel.selection)
                else {
                    return;
                };
                let Some(phone) = network.phones.get(index) else {
                    return;
                };
                let session = match Session::start_workspace(
                    network,
                    index,
                    &project.distro,
                    s.permissions,
                    s.retry,
                ) {
                    Ok(v) => v,
                    Err(e) => {
                        s.finish(State::Failed(e));
                        cx.notify();
                        return;
                    }
                };
                *s = Sharing {
                    permissions: s.permissions,
                    retry: s.retry,
                    distro: project.distro.clone(),
                    phone: phone.name.clone(),
                    origin: network.origin.clone(),
                    state: State::Starting,
                    session: Some(session),
                    ..Default::default()
                };
                s.task = Some(cx.spawn_in(window, async move |this, cx| {
                    let mut tick = Instant::now();
                    loop {
                        cx.background_executor()
                            .timer(Duration::from_millis(35))
                            .await;
                        let refresh = tick.elapsed() >= Duration::from_secs(1);
                        if refresh {
                            tick = Instant::now();
                        }
                        if !this
                            .update_in(cx, |this, window, cx| this.share_poll(refresh, window, cx))
                            .unwrap_or(false)
                        {
                            break;
                        }
                    }
                }));
            }
            Cmd::Invite
                if matches!(s.state, State::Empty | State::Scan(..) | State::Pending(..)) =>
            {
                s.state = State::Inviting;
                s.checked = false;
                s.send(Control::Invite);
            }
            Cmd::Match if matches!(s.state, State::Pending(..)) => s.checked ^= true,
            Cmd::Approve if s.checked => {
                if let State::Pending(id, _, until) = &s.state {
                    if Instant::now() < *until {
                        let msg = Control::Approve { id: id.clone() };
                        s.state = State::Approving;
                        s.checked = false;
                        s.send(msg);
                    }
                }
            }
            Cmd::Pause if !idle && !matches!(s.state, State::Revoking) => {
                s.finish(State::Paused);
                s.task = None;
            }
            Cmd::Ask => {
                s.confirm = if !s.distro.is_empty()
                    && (!idle || !s.device.is_empty() || panel.project.is_none())
                {
                    Some(s.distro.clone())
                } else {
                    panel.project.as_ref().map(|p| p.distro.clone())
                };
            }
            Cmd::Cancel => s.confirm = None,
            Cmd::Revoke if !matches!(s.state, State::Revoking) => {
                let Some(distro) = s.confirm.take() else {
                    return;
                };
                s.reset_channel();
                s.state = State::Revoking;
                if s.session.is_some() && distro == s.distro {
                    s.send(Control::Revoke);
                } else {
                    s.task = Some(cx.spawn(async move |this, cx| {
                        let result = cx
                            .background_executor()
                            .spawn(async move { remote::forget_workspace(&distro) })
                            .await;
                        let _ = this.update(cx, |this, cx| {
                            let s = &mut this.sharing;
                            match result {
                                Ok(()) => {
                                    s.device.clear();
                                    s.finish(State::Revoked);
                                }
                                Err(e) => s.finish(State::Failed(format!(
                                    "No se confirmó la revocación. {e}"
                                ))),
                            }
                            cx.notify();
                        });
                    }));
                }
            }
            _ => return,
        }
        if self.sharing.idle() || matches!(self.sharing.state, State::Revoking) {
            self.bridge = Default::default();
        }
        if let Some(p) = self.remote.as_ref() {
            p.scroll.set_offset(Default::default());
        }
        cx.notify();
    }

    fn share_poll(&mut self, tick: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let mut changed =
            tick && matches!(self.sharing.state, State::Scan(..) | State::Pending(..));
        for event in batch(|| self.sharing.session.as_mut().and_then(Session::poll)) {
            let s = &mut self.sharing;
            if let Ok(Event::WorkspaceCheck { id }) = event {
                if matches!(s.state, State::Connected) {
                    s.send(Control::WorkspaceValidate { id });
                    if s.idle() {
                        cx.notify();
                    }
                }
                continue;
            }
            if let Ok(Event::WorkspaceRequest {
                id,
                request,
                expires_ms,
            }) = event
            {
                let effect = matches!(
                    request["op"].as_str(),
                    Some("terminal.input" | "project.open")
                );
                if !s.current(expires_ms.saturating_sub(if effect { 1700 } else { 0 }))
                    || s.inflight >= 8
                {
                    if matches!(s.state, State::Connected) {
                        s.send(Control::WorkspaceReply {
                            id,
                            response: serde_json::json!({"ok":false,"error":"busy"}),
                        });
                    }
                    continue;
                }
                let op = request["op"].as_str().unwrap_or_default();
                let label = match op {
                    "terminal.screen" => "Consulta de terminal",
                    "terminal.input" => "Entrada a terminal",
                    "files.list" => "Exploración de carpeta",
                    "files.read" => "Lectura de archivo",
                    "project.open" => "Solicitud de apertura",
                    "projects.list" => "Consulta de proyectos",
                    _ => "Operación rechazada",
                };
                changed |= s.activity != Some(label);
                s.activity = Some(label);
                let generation = s.connection();
                s.inflight += 1;
                let permissions = s.permissions;
                let job = self.workspace_rpc(request, permissions, window, cx);
                cx.spawn(async move |this, cx| {
                    let response = job.await;
                    let _ = this.update(cx, |this, cx| {
                        let s = &mut this.sharing;
                        if !generation.ptr_eq(&s.connection()) {
                            return;
                        }
                        s.inflight = s.inflight.saturating_sub(1);
                        if !s.current(expires_ms) {
                            return;
                        }
                        let error = response["error"].as_str().map(str::to_string);
                        if error != s.last_error {
                            s.last_error = error;
                            cx.notify();
                        }
                        s.send(Control::WorkspaceReply { id, response });
                        if s.idle() {
                            cx.notify();
                        }
                    });
                })
                .detach();
            } else {
                let before = s.generation.clone();
                s.event(event);
                if !Arc::ptr_eq(&before, &s.generation) {
                    self.bridge = Default::default();
                }
                if let Some(p) = self.remote.as_ref().filter(|p| p.workspace) {
                    p.scroll.set_offset(Default::default());
                }
                changed = true;
            }
        }
        if changed {
            cx.notify();
        }
        self.sharing.session.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::{batch, Event, Permissions, Sharing, State};
    use std::{
        sync::Arc,
        time::{SystemTime, UNIX_EPOCH},
    };
    fn linked(connected: bool) -> Event {
        Event::WorkspaceState {
            device: "phone".into(),
            server: "pc".into(),
            permissions: Permissions::default(),
            connected,
        }
    }
    fn input() -> Event {
        Event::WorkspaceRequest {
            id: "a".into(),
            request: serde_json::json!({"op":"terminal.input","key":"enter"}),
            expires_ms: u64::MAX,
        }
    }
    #[test]
    fn discard_queued_keystrokes_before_reconnect_or_pause() {
        for next in [
            linked(true),
            linked(false),
            Event::WorkspaceRetry,
            Event::Revoked,
            Event::WorkspaceCancelled { id: "a".into() },
        ] {
            let mut queued = vec![
                Ok(Event::WorkspaceCheck { id: "a".into() }),
                Ok(input()),
                Ok(next),
            ]
            .into_iter();
            let events = batch(|| queued.next());
            assert!(!events.iter().any(|e| matches!(
                e,
                Ok(Event::WorkspaceRequest { .. } | Event::WorkspaceCheck { .. })
            )));
        }
        let mut queued = vec![Ok(input()), Ok(linked(true)), Ok(input())].into_iter();
        assert_eq!(batch(|| queued.next()).len(), 2);
    }
    #[test]
    fn registration_and_route_do_not_authorize_commands() {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64;
        let mut s = Sharing::default();
        s.event(Ok(linked(false)));
        assert!(!s.current(now + 2000));
        s.event(Ok(linked(true)));
        assert!(s.current(now + 2000));
        assert!(!s.current(now - 1));
        let session = s.generation.clone();
        s.event(Ok(linked(true)));
        assert!(!Arc::ptr_eq(&session, &s.generation));
        s.event(Ok(Event::WorkspaceRetry));
        assert!(!s.current(now + 2000));
        s.event(Ok(Event::WorkspaceState {
            server: "pc".into(),
            device: "phone".into(),
            permissions: Permissions {
                screen: true,
                ..Default::default()
            },
            connected: true,
        }));
        assert!(matches!(s.state, State::Failed(_)));
    }
}
