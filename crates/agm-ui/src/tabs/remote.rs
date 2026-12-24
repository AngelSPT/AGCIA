//! Story 196. El panel pertenece a la pestaña WSL visible y posee la sesión privada.
use super::*;
use crate::scrollbar::ScrollbarState;
use agm_core::remote::{self, Network, Session};
use agm_proto::remote::Control;
use std::cell::OnceCell;
use std::time::{Duration, Instant};

mod render;
mod sharing;
mod state;
pub(super) use sharing::Sharing;

use state::{Access, End, Phase};

const POLL: Duration = Duration::from_millis(100);
const EVENTS_PER_POLL: usize = 32;

#[derive(Clone, PartialEq, Eq)]
struct Project {
    tab: String,
    distro: String,
    path: String,
}

#[derive(Default)]
enum Discovery {
    #[default]
    Idle,
    Loading,
    Loaded(Network),
    Failed(String),
}

pub(super) struct Panel {
    workspace: bool,
    project: Option<Project>,
    prev: Restore,
    focus: FocusHandle,
    focus_pending: bool,
    scroll: ScrollHandle,
    bar: OnceCell<ScrollbarState>,
    discovery: Discovery,
    selection: Option<usize>,
    access: Access,
    session: Option<Session>,
    generation: Arc<()>,
    discovery_task: Option<Task<()>>,
    poll_task: Option<Task<()>>,
}

#[derive(Clone, Copy)]
enum Action {
    Mode,
    Discover,
    Phone(usize),
    ToggleSubmit,
    ToggleShareAnswer,
    ToggleRemember,
    ToggleDecide,
    AskForget,
    Forget,
    CancelForget,
    Start,
    Invite,
    Resume,
    Check,
    Approve,
    Revoke,
    Stop,
    Reset,
    Close,
}

impl Panel {
    fn apply_event(&mut self, event: Result<agm_proto::remote::Event, String>, now: Instant) {
        if !matches!(
            event,
            Ok(agm_proto::remote::Event::Activity { .. }
                | agm_proto::remote::Event::Watching { .. })
        ) {
            self.scroll.set_offset(point(Pixels::ZERO, Pixels::ZERO));
        }
        match event {
            Ok(event) => {
                if !self.access.apply(event, now) {
                    self.session = None;
                }
            }
            Err(e) => self.end(End::Failed(e)),
        }
    }

    fn end(&mut self, end: End) {
        self.access.end(end);
        self.session = None;
        self.scroll.set_offset(point(Pixels::ZERO, Pixels::ZERO));
    }

    fn send(&mut self, control: Control) -> bool {
        match self.session.as_ref().map(|s| s.send(control)) {
            Some(Ok(())) => true,
            Some(Err(e)) => {
                self.end(End::Failed(e));
                false
            }
            None => false,
        }
    }
}

impl WorkspaceView {
    fn remote_project(&self) -> Option<Project> {
        if self.special() {
            return None;
        }
        let Root::Wsl { distro, path } = self.active_root()? else {
            return None;
        };
        Some(Project {
            tab: self.ws.tabs.get(self.ws.active)?.session.clone(),
            distro,
            path,
        })
    }

    pub(super) fn check_remote_project(&mut self, cx: &mut Context<Self>) {
        if self
            .remote
            .as_ref()
            .is_some_and(|p| p.project != self.remote_project())
        {
            self.close_remote(false, cx);
        }
    }

    pub(super) fn open_remote(
        &mut self,
        prev: Restore,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_gen += 1;
        self.check_remote_project(cx);
        if let Some(panel) = &mut self.remote {
            panel.focus_pending = true;
            panel.focus.focus(window, cx);
        } else {
            let focus = cx.focus_handle();
            focus.focus(window, cx);
            self.remote = Some(Panel {
                workspace: true,
                project: self.remote_project(),
                prev,
                focus,
                focus_pending: true,
                scroll: ScrollHandle::new(),
                bar: OnceCell::new(),
                discovery: Discovery::Idle,
                selection: None,
                access: Access::default(),
                session: None,
                generation: Arc::new(()),
                discovery_task: None,
                poll_task: None,
            });
        }
        self.focus_pending = false;
        cx.notify();
    }

    pub(super) fn close_remote(&mut self, restore: bool, cx: &mut Context<Self>) -> bool {
        let Some(panel) = self.remote.take() else {
            return false;
        };
        let prev = panel.prev;
        drop(panel);
        if restore {
            self.restore = prev;
            self.focus_pending = true;
            self.focus_now(prev, cx);
        }
        cx.notify();
        true
    }

    pub(super) fn remote_key(
        &mut self,
        key: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(panel) = self
            .remote
            .as_ref()
            .filter(|p| p.focus.contains_focused(window, cx))
        else {
            return false;
        };
        let m = key.modifiers;
        if m.control || m.alt || m.platform {
            return false;
        }
        match key.key.as_str() {
            "escape" if !m.shift => self.close_remote(true, cx),
            "tab" => {
                if m.shift {
                    window.focus_prev(cx);
                } else {
                    window.focus_next(cx);
                }
                true
            }
            "pageup" | "pagedown" => {
                let scroll = &panel.scroll;
                let mut offset = scroll.offset();
                let height = scroll.bounds().size.height;
                offset.y += if key.key == "pageup" { height } else { -height };
                scroll.set_offset(offset);
                cx.notify();
                true
            }
            _ => false,
        }
    }

    fn remote_action(&mut self, action: Action, cx: &mut Context<Self>) {
        self.check_remote_project(cx);
        if matches!(action, Action::Close) {
            self.close_remote(true, cx);
            return;
        }
        let Some(panel) = &mut self.remote else {
            return;
        };
        let setup = matches!(panel.access.phase, Phase::Setup);
        match action {
            Action::Mode if setup && panel.session.is_none() && self.sharing.idle() => {
                panel.workspace = !panel.workspace;
                panel.discovery_task = None;
                panel.selection = None;
                panel.discovery = Discovery::Idle;
                panel.scroll.set_offset(Default::default());
            }
            Action::Discover if setup => self.discover_remote(cx),
            Action::Phone(i) if setup => {
                if matches!(&panel.discovery, Discovery::Loaded(n) if i < n.phones.len()) {
                    panel.selection = Some(i);
                }
            }
            Action::ToggleSubmit if setup => panel.access.toggle_submit(),
            Action::ToggleShareAnswer if setup => panel.access.toggle_share_answer(),
            Action::ToggleRemember if setup => panel.access.toggle_remember(),
            Action::AskForget if setup && panel.project.is_some() => {
                panel.access.phase = Phase::ConfirmForget;
                panel.scroll.set_offset(point(Pixels::ZERO, Pixels::ZERO));
                panel.focus_pending = true;
            }
            Action::CancelForget if matches!(panel.access.phase, Phase::ConfirmForget) => {
                panel.access.phase = Phase::Setup;
                panel.focus_pending = true;
            }
            Action::Forget if matches!(panel.access.phase, Phase::ConfirmForget) => {
                self.forget_remote(cx)
            }
            Action::ToggleDecide if setup => {
                panel.access.limits.decide = !panel.access.limits.decide
            }
            Action::Start if setup => self.start_remote(cx),
            Action::Resume
                if matches!(panel.access.phase, Phase::Ready) && panel.access.limits.remember =>
            {
                if panel.send(Control::Resume) {
                    panel.access.phase = Phase::Resuming;
                    panel.focus_pending = true;
                }
            }
            Action::Invite if matches!(panel.access.phase, Phase::Ready) => {
                if panel.send(Control::Invite) {
                    panel.access.phase = Phase::Generating;
                    panel.focus_pending = true;
                }
            }
            Action::Check
                if panel
                    .access
                    .remaining(Instant::now())
                    .is_some_and(|s| s > 0) =>
            {
                if let Phase::Verify { checked } = &mut panel.access.phase {
                    *checked = !*checked;
                }
            }
            Action::Approve => {
                if let Some(request) = panel.access.approval(Instant::now()) {
                    if panel.send(Control::Approve {
                        id: request.id.clone(),
                    }) {
                        panel.access.phase = Phase::Approving;
                        panel.focus_pending = true;
                    }
                }
            }
            Action::Revoke
                if matches!(
                    panel.access.phase,
                    Phase::Verify { .. } | Phase::Linked | Phase::Dormant
                ) =>
            {
                if panel.send(Control::Revoke) {
                    panel.access.revoke();
                    panel.scroll.set_offset(point(Pixels::ZERO, Pixels::ZERO));
                    panel.focus_pending = true;
                }
            }
            Action::Stop if panel.session.is_some() => {
                if matches!(panel.access.phase, Phase::Preparing) {
                    panel.end(End::Cancelled);
                } else if panel.send(Control::Stop) {
                    panel.access.stop();
                    panel.scroll.set_offset(point(Pixels::ZERO, Pixels::ZERO));
                }
                panel.focus_pending = true;
            }
            Action::Reset if matches!(panel.access.phase, Phase::End(_)) => {
                panel.access = Access::default();
                panel.discovery = Discovery::Idle;
                panel.selection = None;
                panel.focus_pending = true;
            }
            _ => {}
        }
        cx.notify();
    }

    fn forget_remote(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = &mut self.remote else {
            return;
        };
        let Some(project) = &panel.project else {
            return;
        };
        let distro = project.distro.clone();
        let generation = panel.generation.clone();
        panel.access.phase = Phase::Forgetting;
        panel.focus_pending = true;
        panel.discovery = Discovery::Idle;
        panel.selection = None;
        panel.discovery_task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { remote::forget(&distro) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.check_remote_project(cx);
                if let Some(panel) = this
                    .remote
                    .as_mut()
                    .filter(|p| Arc::ptr_eq(&p.generation, &generation))
                {
                    panel.end(match result {
                        Ok(()) => End::Forgotten,
                        Err(e) => End::Failed(e),
                    });
                    cx.notify();
                }
            });
        }));
    }

    fn discover_remote(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = &mut self.remote else {
            return;
        };
        if panel.project.is_none() || matches!(panel.discovery, Discovery::Loading) {
            return;
        }
        let workspace = panel.workspace;
        panel.discovery = Discovery::Loading;
        panel.selection = None;
        panel.focus_pending = true;
        let generation = panel.generation.clone();
        panel.discovery_task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    if workspace {
                        remote::discover_workspace()
                    } else {
                        remote::discover()
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.check_remote_project(cx);
                if let Some(panel) = this
                    .remote
                    .as_mut()
                    .filter(|p| Arc::ptr_eq(&p.generation, &generation))
                {
                    panel.discovery = match result {
                        Ok(network) => Discovery::Loaded(network),
                        Err(e) => Discovery::Failed(e),
                    };
                    cx.notify();
                }
            });
        }));
    }

    fn start_remote(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = &mut self.remote else {
            return;
        };
        let (Some(project), Discovery::Loaded(network), Some(index)) =
            (&panel.project, &panel.discovery, panel.selection)
        else {
            return;
        };
        panel.focus_pending = true;
        let limits = panel.access.limits;
        match Session::start(network, index, &project.distro, &project.path, limits) {
            Ok(session) => {
                panel.session = Some(session);
                panel.access.phase = Phase::Preparing;
            }
            Err(e) => {
                panel.end(End::Failed(e));
                return;
            }
        }
        let generation = panel.generation.clone();
        panel.poll_task = Some(cx.spawn(async move |this, cx| {
            let mut clock = Instant::now();
            loop {
                cx.background_executor().timer(POLL).await;
                let now = Instant::now();
                let tick = now.duration_since(clock) >= Duration::from_secs(1);
                if tick {
                    clock = now;
                }
                let active = this.update(cx, |this, cx| {
                    this.check_remote_project(cx);
                    let Some(panel) = this
                        .remote
                        .as_mut()
                        .filter(|p| Arc::ptr_eq(&p.generation, &generation))
                    else {
                        return false;
                    };
                    let mut changed = tick
                        && (panel.access.deadline.is_some()
                            || panel.access.remembered_until.is_some()
                            || !panel.access.activity.is_empty());
                    for _ in 0..EVENTS_PER_POLL {
                        let Some(event) = panel.session.as_mut().and_then(Session::poll) else {
                            break;
                        };
                        panel.apply_event(event, now);
                        changed = true;
                    }
                    if changed {
                        cx.notify();
                    }
                    panel.session.is_some()
                });
                if !active.unwrap_or(false) {
                    break;
                }
            }
        }));
    }
}
