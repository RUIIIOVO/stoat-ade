//! Reconcile live Herdr terminal identities with the local layout. Terminal
//! addresses can be reused after a daemon restart, so creation time matters.
use super::*;
use stoat_herdr::{Snapshot, Terminal};
use stoat_link::{
    PaneId,
    continuity::{self, Identity},
};

pub(super) fn state_of(t: &Terminal) -> Status {
    if t.agent.is_none()
        && t.foreground.as_ref().is_some_and(|f| {
            let exe = f
                .name
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or("")
                .trim_start_matches('-')
                .to_ascii_lowercase();
            !matches!(
                exe.trim_end_matches(".exe"),
                "sh" | "zsh"
                    | "bash"
                    | "dash"
                    | "ksh"
                    | "fish"
                    | "nu"
                    | "cmd"
                    | "powershell"
                    | "pwsh"
            )
        })
    {
        return Status::Running;
    }
    match t.status.as_ref().map(|s| s.state.as_str()) {
        Some("working" | "running") => Status::Running,
        Some("blocked" | "waiting") => Status::Waiting,
        Some("error" | "failed") => Status::Error,
        Some("done" | "completed") => Status::Done,
        _ => Status::Idle,
    }
}
fn waiting_status(t: &Terminal) -> Option<stoat_herdr::Status> {
    t.status
        .as_ref()
        .filter(|s| matches!(s.state.as_str(), "blocked" | "waiting"))
        .cloned()
}

fn terminal_host(t: &Terminal) -> Option<u64> {
    match t.address.split_once('/') {
        None => Some(0),
        Some((name, _)) => name.strip_prefix("stoat-")?.parse().ok(),
    }
}
fn pane_title(t: &Terminal, kind: Kind) -> String {
    if t.codex_resume.is_some() && !t.title.is_empty() {
        return t.title.clone();
    }
    if let Some(name) = t.labels.get("title").filter(|name| !name.trim().is_empty()) {
        return name.clone();
    }
    t.status
        .as_ref()
        .map(|s| &s.title)
        .filter(|s| !s.is_empty())
        .or_else(|| (!t.title.is_empty()).then_some(&t.title))
        .cloned()
        .unwrap_or_else(|| {
            if kind == Kind::Terminal {
                model::directory_name(&t.cwd)
            } else {
                kind.name().to_owned()
            }
        })
}
fn record_probe(available: &mut HashMap<u64, AgentProbe>, host: &mut Host, result: AgentProbe) {
    // An empty PATH and a failed probe both leave the saved preference intact.
    // Only positive evidence can change the default.
    if let Ok(list) = &result {
        if list.len() == 1 {
            host.agent = Some(list[0]);
        } else if !list.is_empty() && host.agent.is_some_and(|k| !list.contains(&k)) {
            host.agent = None;
        }
    }
    available.insert(host.id, result);
}

impl State {
    // Keep the local pane ID. Layout, focus, recipients and unacknowledged
    // deliveries all refer to this ID, not the replacement PTY.
    fn follow_replacements(&mut self, terminals: &[Terminal]) -> Vec<u64> {
        if !terminals.iter().any(|t| t.previous().is_some()) {
            return Vec::new();
        }
        let saved = self
            .panes
            .values()
            .filter(|p| p.host == 0 && !p.shell)
            .map(|p| {
                (
                    Identity {
                        id: PaneId {
                            address: p.address.clone(),
                            created_ms: p.created_ms,
                        },
                        agent: p.kind.icon(),
                        launch: p.launch_id.as_deref(),
                    },
                    p.id,
                )
            });
        let endpoint = |(address, created_ms)| PaneId {
            address,
            created_ms,
        };
        let incoming = terminals.iter().map(|t| {
            (
                Identity {
                    id: PaneId {
                        address: t.address.clone(),
                        created_ms: t.created_ms,
                    },
                    agent: t.agent.as_deref().unwrap_or("terminal"),
                    launch: t.launch_id(),
                },
                t.previous().map(endpoint),
                t.origin().map(endpoint),
            )
        });
        let moves = continuity::replacements(saved, incoming);
        let mut replaced = Vec::new();
        for (next, id) in moves {
            let p = self.panes.get_mut(&id).unwrap();
            p.mirror = Default::default();
            p.address = next.address;
            p.created_ms = next.created_ms;
            replaced.push(id);
        }
        replaced
    }
}

impl App {
    pub fn host(&self, id: u64) -> Option<&Host> {
        self.state.settings.hosts.iter().find(|h| h.id == id)
    }
    pub fn online(&self, host: u64) -> bool {
        self.connected.contains(&host)
    }
    pub fn refreshing_agents(&self) -> bool {
        !self.refreshing_agents.is_empty()
    }
    pub fn discovering(&self, host: u64) -> bool {
        self.online(host)
            && (!self.available.contains_key(&host) || self.refreshing_agents.contains(&host))
    }
    pub fn agents(&self, host: u64) -> &[Kind] {
        self.available
            .get(&host)
            .and_then(|result| result.as_deref().ok())
            .unwrap_or_default()
    }
    pub fn discovery_error(&self, host: u64) -> Option<&str> {
        self.available
            .get(&host)?
            .as_ref()
            .err()
            .map(String::as_str)
    }
    pub fn discovery_hint(&self, host: u64) -> Option<&'static str> {
        let s = &self.state.settings;
        if !self.online(host) {
            return Some(s.t("主机已断开", "Host disconnected"));
        }
        match self.available.get(&host) {
            None => Some(s.t("正在检测智能体…", "Detecting agents…")),
            Some(Err(_)) => Some(s.t("智能体检测失败", "Agent detection failed")),
            Some(Ok(list)) if list.is_empty() => Some(s.t("未检测到智能体", "No agents detected")),
            Some(Ok(_)) => None,
        }
    }
    pub fn reconnect(&mut self, id: u64) {
        if let Some(issue) = self.offline {
            if issue == Offline::Disconnected {
                self.offline = Some(Offline::Reconnecting);
                self.backend.request(Request::Refresh);
            } else if issue != Offline::Reconnecting {
                self.offline_expanded = true;
            }
            return;
        }
        if self.online(id) {
            // Keep the last successful list while the refresh is in flight.
            if !self.discovering(id) && self.refreshing_agents.insert(id) {
                self.backend.request(Request::Discover(id, machine(id)));
            }
            return;
        }
        if id == 0 {
            self.backend.request(Request::Refresh);
            return;
        }
        let Some(host) = self.host(id) else { return };
        let target = ssh_target(host);
        self.backend
            .request(Request::Connect(id, machine(id).unwrap(), target));
    }
    pub fn disconnect(&mut self, id: u64) {
        let Some(name) = machine(id) else { return };
        let Some(host) = self.host(id) else { return };
        self.backend
            .request(Request::Disconnect(name, ssh_target(host)));
        self.connected.remove(&id);
        self.detach_host(id);
    }
    fn detach_host(&mut self, id: u64) {
        self.refreshing_agents.remove(&id);
        self.available.remove(&id);
        for p in self.state.panes.values().filter(|p| p.host == id) {
            self.backend.input(Input::Detach(p.id));
            self.attached.remove(&p.id);
            self.attaching.remove(&p.id);
            conversation::detach(&mut self.conversation_ui, p.id);
        }
    }
    pub fn remove_host(&mut self, id: u64) {
        if id == 0 || self.host(id).is_none() {
            return;
        }
        self.state.remove_host_messages(id);
        if self.state.unsent.is_empty() {
            self.recovering = false;
        }
        self.disconnect(id);
        let ids: Vec<_> = self
            .state
            .panes
            .values()
            .filter(|p| p.host == id)
            .map(|p| p.id)
            .collect();
        for id in ids {
            self.forget(id);
        }
        let projects: Vec<_> = self
            .state
            .spaces
            .iter()
            .filter(|s| s.host == id)
            .map(|s| s.id)
            .collect();
        for project in projects {
            self.state.remove_project(project);
        }
        self.state.settings.hosts.retain(|h| h.id != id);
        self.save_workspace();
    }
    fn forget(&mut self, id: u64) {
        let was_active = self.state.active == Some(id);
        self.preserving.remove(&id);
        self.configuring.remove(&id);
        self.state.forget(id);
        self.backend.input(Input::Detach(id));
        self.attaching.remove(&id);
        self.attached.remove(&id);
        self.retry.remove(&id);
        self.sizes.remove(&id);
        conversation::remove(&mut self.conversation_ui, id);
        if was_active {
            self.focus = self.state.auto_focus_target();
        }
        if self.close_pending.as_ref().is_some_and(|p| p.id == id) {
            self.close_pending = None;
        }
    }
    fn attach(&mut self, id: u64) {
        if self.attaching.contains(&id)
            || self.attached.contains(&id)
            || self.retry.get(&id).is_some_and(|t| *t > Instant::now())
        {
            return;
        }
        let Some(p) = self.state.panes.get(&id).filter(|p| self.online(p.host)) else {
            return;
        };
        let (w, h) = self.sizes.get(&id).copied().unwrap_or((96, 28));
        self.attaching.insert(id);
        self.backend
            .request(Request::Attach(id, self.target(p), w, h));
    }
    fn split_source(&self, t: &Terminal, host: u64) -> Option<(u64, Axis)> {
        let source = t.labels.get("stoat-split-address")?;
        let created = t.labels.get("stoat-split-created")?.parse::<u64>().ok()?;
        let axis = match t.labels.get("stoat-split-axis")?.as_str() {
            "right" => Axis::X,
            "down" => Axis::Y,
            _ => return None,
        };
        let pane = self
            .state
            .panes
            .values()
            .find(|p| p.address == *source && p.host == host && p.created_ms == created)?;
        Some((pane.id, axis))
    }
    fn created(&mut self, t: Terminal, launch: Option<Launch>) -> Option<u64> {
        let host = launch
            .as_ref()
            .map(|s| s.host)
            .or_else(|| terminal_host(&t))?;
        self.host(host)?;
        if host != 0 && !self.online(host) {
            return None;
        }
        let id = if let Some(spec) = &launch {
            if !self.state.selectors.contains_key(&spec.selector) {
                return None;
            }
            spec.selector
        } else {
            self.state.next_id()
        };
        let kind = launch
            .as_ref()
            .map(|s| s.kind)
            .or_else(|| t.agent.as_deref().and_then(Kind::parse))
            .unwrap_or(Kind::Terminal);
        let split = self.split_source(&t, host);
        let inherited = split
            .and_then(|(id, _)| self.state.panes.get(&id))
            .filter(|p| p.kind == kind)
            .map_or(self.state.settings.start_terminal, |p| p.cli);
        let cli = kind == Kind::Terminal || launch.as_ref().map_or(inherited, |s| s.cli);
        let cwd = if let Some(history) = &t.codex_resume {
            history.cwd.clone()
        } else if t.cwd.is_empty() {
            launch
                .as_ref()
                .map(|s| s.path.clone())
                .unwrap_or_else(|| "~".to_owned())
        } else {
            t.cwd.clone()
        };
        let pane = Pane {
            id,
            host,
            cwd,
            kind,
            address: t.address.clone(),
            launch_id: t.launch_id().map(str::to_owned),
            title: pane_title(&t, kind),
            created_ms: t.created_ms,
            codex_thread: t.thread.clone(),
            cli,
            read: false,
            renamed: false,
            status: state_of(&t),
            waiting: waiting_status(&t),
            draft: String::new(),
            mirror: Default::default(),
            references: Vec::new(),
            recipient: None,
            shell: kind == Kind::Terminal,
        };
        self.sizes
            .insert(id, (t.cols.clamp(1, 1000), t.rows.clamp(1, 500)));
        self.state.place(pane, None, split);
        if let Some(title) = self.state.selector_titles.remove(&id) {
            self.rename(id, title);
        }
        if t.codex_resume.is_some() {
            self.state.conversations.insert(id);
        }
        if launch.is_some() && self.state.closed.contains(&id) {
            self.finish_close(id);
            return Some(id);
        }
        if launch.is_some() && self.state.active == Some(id) {
            self.workspace_ui.close_tree();
            self.activate(id);
        }
        Some(id)
    }
    // Keep the existing attachment (and the history reader keyed by its
    // address) with the resumed conversation. Replace just its old layout
    // leaf so the original tab, split ratios, sibling panes and draft survive.
    fn preserve_codex(&mut self, id: u64, live: Terminal, original: Terminal) {
        self.preserving.remove(&id);
        let Some(history) = live.codex_resume.as_ref() else {
            return;
        };
        if self.state.locate(id).is_none() {
            return;
        }
        let Some(current) = self.state.panes.get(&id) else {
            return;
        };
        if current.address != live.address
            || current.created_ms != live.created_ms
            || current.codex_thread.as_ref() == Some(&history.id)
        {
            return;
        }
        let mut prior = current.clone();
        prior.id = self.state.next_id();
        prior.address = original.address.clone();
        prior.created_ms = original.created_ms;
        prior.launch_id = original.launch_id().map(str::to_owned);
        prior.codex_thread = original
            .thread
            .clone()
            .or_else(|| original.labels.get("stoat-thread").cloned());
        prior.mirror = Default::default();
        prior.status = state_of(&original);
        prior.waiting = waiting_status(&original);
        if !prior.renamed && prior.codex_thread.is_none() {
            prior.title = Kind::Codex.name().to_owned();
        }
        self.state.move_conversation(id, prior.id);
        self.state.conversations.insert(id);
        self.sizes
            .insert(prior.id, (original.cols.max(1), original.rows.max(1)));
        self.state.panes.insert(prior.id, prior);
        let mut resumed = self.state.panes.remove(&id).unwrap();
        resumed.codex_thread = Some(history.id.clone());
        resumed.launch_id = live.launch_id().map(str::to_owned);
        resumed.cwd = history.cwd.clone();
        resumed.title = pane_title(&live, Kind::Codex);
        resumed.status = state_of(&live);
        resumed.waiting = waiting_status(&live);
        resumed.renamed = false;
        resumed.references.clear();
        resumed.recipient = None;
        resumed.draft.clear();
        resumed.mirror = Default::default();
        resumed.cli = false;
        resumed.read = self.state.active == Some(id);
        self.state.place(resumed, None, None);
        if self.state.active == Some(id) {
            self.state.zoom = None;
            self.workspace_ui.reveal_active();
            self.focus = self.state.auto_focus_target();
        }
        self.save_workspace();
    }

    fn reconcile(&mut self, snapshot: Snapshot) {
        if self.offline.take().is_some() {
            self.offline_expanded = false;
            self.notify(Notice::new(
                NoticeKind::Success,
                self.state
                    .settings
                    .t("本机终端服务已恢复", "Local terminal service reconnected"),
            ));
        }
        let mut online = HashSet::from([0]);
        for h in &self.state.settings.hosts {
            if h.id != 0
                && snapshot.machines.iter().any(|m| {
                    m.state == "connected"
                        && Some(&m.name) == machine(h.id).as_ref()
                        && remote_matches(m, &ssh_target(h))
                })
            {
                online.insert(h.id);
            }
        }
        let old = std::mem::replace(&mut self.connected, online);
        for host in old.difference(&self.connected).copied().collect::<Vec<_>>() {
            self.detach_host(host);
        }
        for host in self.connected.difference(&old).copied().collect::<Vec<_>>() {
            if host != 0
                && let Some(h) = self.host(host)
            {
                self.notify(Notice::new(
                    NoticeKind::Success,
                    format!(
                        "{} · {}",
                        h.name,
                        self.state.settings.t("已连接", "Connected")
                    ),
                ));
            }
            self.available.remove(&host);
            self.backend.request(Request::Discover(host, machine(host)));
        }
        for id in self.state.follow_replacements(&snapshot.terminals) {
            self.backend.input(Input::Detach(id));
            self.attached.remove(&id);
            self.attaching.remove(&id);
            self.retry.remove(&id);
            self.visible.retain(|v| *v != id);
            conversation::detach(&mut self.conversation_ui, id);
        }
        let mut existing: HashMap<_, _> = self
            .state
            .panes
            .values()
            .map(|p| ((p.address.clone(), p.created_ms), p.id))
            .collect();
        let mut terminals = snapshot.terminals;
        terminals.sort_by_key(|t| t.created_ms);
        for t in terminals {
            let Some(id) = existing.remove(&(t.address.clone(), t.created_ms)) else {
                self.created(t, None);
                continue;
            };
            // A dedicated picker owns no earlier chat. Adopt its first
            // verified selection directly, leaving the source pane untouched.
            if t.agent.as_deref() == Some("codex")
                && t.launch_id().is_some()
                && t.argv.len() == 4
                && t.argv[3] == "resume"
                && let Some(history) = &t.codex_resume
                && let Some(p) = self.state.panes.get_mut(&id)
                && p.codex_thread.is_none()
            {
                p.codex_thread = Some(history.id.clone());
                p.cli = false;
                self.state.conversations.insert(id);
                if self.state.active == Some(id) {
                    self.focus = self.state.auto_focus_target();
                }
            }
            if let Some(previous) = t.codex_resume.as_ref().and_then(|h| h.previous.as_ref())
                && let Some(p) = self.state.panes.get_mut(&id)
                && p.codex_thread.is_none()
            {
                p.codex_thread = Some(previous.clone());
            }
            let Some(pane) = self.state.panes.get(&id) else {
                continue;
            };
            if let Some(history) = &t.codex_resume
                && t.agent.as_deref() == Some("codex")
                && pane.codex_thread.as_ref() != Some(&history.id)
                && !pane.shell
                && pane.host == 0
            {
                // Leave the CLI alone until the user returns to the chat view.
                if !pane.cli && !self.preserving.contains_key(&id) {
                    self.preserving.insert(id, history.id.clone());
                    self.backend.request(Request::PreserveCodex {
                        pane: id,
                        target: self.target(pane),
                        resumed: history.id.clone(),
                        previous: pane.codex_thread.clone(),
                        cwd: pane.cwd.clone(),
                    });
                }
                continue;
            }
            let p = self.state.panes.get_mut(&id).unwrap();
            if let Some(thread) = &t.thread {
                p.codex_thread = Some(thread.clone());
            }
            p.launch_id = t.launch_id().map(str::to_owned);
            if let Some(kind) = t.agent.as_deref().and_then(Kind::parse) {
                p.kind = kind;
            } else if p.shell || t.foreground.is_some() {
                p.shell = true;
                p.kind = Kind::Terminal;
                p.cli = true;
            }
            let status = state_of(&t);
            // A second prompt can replace the first without leaving Waiting.
            p.waiting = waiting_status(&t);
            // A replacement can start idle. Do not erase an unacknowledged
            // completion/error until the pane is read or a new task starts.
            let unread = !p.read && matches!(p.status, Status::Done | Status::Error);
            if p.status != status && !(unread && status == Status::Idle && t.previous().is_some()) {
                p.status = status;
                p.read = false;
            }
            if !p.renamed
                || (t.codex_resume.is_none()
                    && t.labels
                        .get("title")
                        .is_some_and(|name| !name.trim().is_empty()))
            {
                p.title = pane_title(&t, p.kind);
            }
            let current = t
                .codex_resume
                .as_ref()
                .map(|history| &history.cwd)
                .or_else(|| {
                    t.foreground
                        .as_ref()
                        .map(|fg| &fg.cwd)
                        .filter(|s| !s.is_empty())
                })
                .unwrap_or(&t.cwd);
            if !current.is_empty() {
                p.cwd = current.clone();
            }
        }
        let missing: Vec<_> = existing
            .into_values()
            .filter(|id| {
                self.state
                    .panes
                    .get(id)
                    .is_some_and(|p| self.online(p.host))
            })
            .collect();
        // Resolve all host IDs before forgetting any pane. A directed draft's
        // source and recipient can disappear in the same Core snapshot.
        let drafts = self.state.take_unmatched_drafts(&missing);
        for id in missing {
            self.forget(id);
        }
        for message in drafts {
            self.reject(message);
        }
        if self.state.active.is_none()
            && self.state.project.is_none()
            && self.state.settings.restore
        {
            let active = self
                .state
                .projects()
                .flat_map(|s| &s.tabs)
                .flat_map(Layout::leaves)
                .find(|id| !self.state.closed.contains(id));
            self.state.active = active;
            self.focus = self.state.auto_focus_target();
        }
    }
    fn delivery(&mut self, ticket: u64, result: Result<backend::Delivered, String>) {
        // A removed host has already discarded these records. A late reply
        // must never recreate the message or restore its recipient.
        let Some(mut message) = self.state.pending_messages.remove(&ticket) else {
            return;
        };
        if matches!(result, Ok(backend::Delivered::Chat(_))) {
            self.state
                .conversations
                .insert(message.recipient.unwrap_or(message.source));
        }
        match result {
            Ok(backend::Delivered::Command(created)) => {
                if let Some(p) = self.state.panes.get_mut(&message.source)
                    && p.created_ms == created
                {
                    p.cli = true;
                    p.mirror = Default::default();
                    if self.state.active == Some(p.id) {
                        self.focus = Some(p.id);
                    }
                }
            }
            Ok(backend::Delivered::Chat(Some(created))) => {
                if let Some(p) = self.state.panes.get_mut(&message.source)
                    && p.created_ms == created
                {
                    p.mirror.original = None;
                }
            }
            Ok(backend::Delivered::Chat(None)) => {}
            Err(error) => {
                let s = &self.state.settings;
                message.error = match error.split_once(':').map(|(code, _)| code) {
                    Some("login") => s.t("Claude Code 尚未登录，请切换到终端运行 /login。草稿已保留。","Sign in with /login in Terminal. Your draft is saved.").to_owned(),
                    Some("command") => s.t(
                        "请在本机对话中单独输入命令。含引用、多行或过长的命令请在终端处理。",
                        "Use a standalone command in local chat. Review references, long or multiline commands in Terminal.",
                    ).to_owned(),
                    Some("reference") => s.t(
                        "无法读取引用对话的消息。草稿已保留，请检查或移除引用。",
                        "No readable messages in the referenced chat. Draft saved. Check or remove the reference.",
                    ).to_owned(),
                    Some("editor") => s
                        .t(
                            "无法确认终端输入框是否为空。草稿已保留，请到终端核对后发送。",
                            "Check the terminal input before sending. Your draft is saved.",
                        )
                        .to_owned(),
                    Some("draft") => s
                        .t(
                            "终端草稿与当前消息不一致。请到终端核对，当前草稿已保留。",
                            "Check the draft in the terminal first. Your chat draft is saved.",
                        )
                        .to_owned(),
                    Some("blocked") => s
                        .t(
                            "请先在目标终端处理当前提示。当前草稿已保留。",
                            "Finish the prompt in the target terminal first. Your draft is saved.",
                        )
                        .to_owned(),
                    _ => s
                        .t(
                            "无法确认消息是否送达，请先核对会话记录。",
                            "Delivery is uncertain. Check the conversation before sending again.",
                        )
                        .to_owned(),
                };
                self.reject(message)
            }
        }
        // Persist the receipt alongside the restored draft or terminal view.
        self.save_workspace();
    }
    pub(super) fn pump(&mut self, ctx: &Context) {
        let start = Instant::now();
        while let Ok(e) = self.backend.events.try_recv() {
            match e {
                Event::Snapshot(s) => self.reconcile(s),
                Event::Delivery(ticket, result) => self.delivery(ticket, result),
                Event::InterruptedSwitch(ids) => {
                    let names = ids.join(", ");
                    let s = &self.state.settings;
                    self.failure(
                        s.t(
                            "会话设置切换中断，请先在 Herdr 核对终端。",
                            "Session switch interrupted. Check the terminals in Herdr.",
                        ),
                        names,
                    );
                }
                Event::Configured(id) => {
                    self.configuring.remove(&id);
                }
                Event::Choices(address, created, choices, mode) => {
                    if let Some(p) = self.state.panes.values().find(|p| {
                        self.visible.contains(&p.id)
                            && p.address == address
                            && p.created_ms == created
                    }) {
                        conversation::choices(&mut self.conversation_ui, p.id, choices, mode);
                    }
                }
                Event::ChildHistory(watch, entries) => {
                    if self.visible.contains(&watch.window)
                        && let Some(child) = self.state.children.get(&watch.window)
                        && child.key == watch.key
                        && self.state.panes.get(&child.parent).is_some_and(|p| {
                            p.address == watch.address && p.created_ms == watch.created
                        })
                    {
                        conversation::transcript(
                            &mut self.conversation_ui,
                            watch.window,
                            entries,
                            None,
                        );
                    }
                }
                Event::Transcript(address, created, entries, usage) => {
                    if let Some(p) = self
                        .state
                        .panes
                        .values()
                        .find(|p| p.address == address && p.created_ms == created)
                    {
                        let id = p.id;
                        if !entries.is_empty() {
                            self.state.conversations.insert(id);
                            self.state.sync_children(id, &entries);
                        }
                        if self.visible.contains(&id) {
                            conversation::transcript(&mut self.conversation_ui, id, entries, usage);
                        }
                    }
                }
                Event::Created(spec, t) => {
                    self.launching.remove(&spec.selector);
                    self.created(*t, Some(spec));
                }
                Event::CodexPreserved {
                    pane,
                    live,
                    original,
                } => {
                    self.preserve_codex(pane, *live, *original);
                }
                Event::PreserveFailed(id, reason) => {
                    if let Some(thread) = self.preserving.remove(&id)
                        && let Some(pane) = self.state.panes.get_mut(&id)
                    {
                        // Avoid repeatedly launching a replacement on every refresh.
                        pane.codex_thread = Some(thread);
                        self.failure(
                            self.state
                                .settings
                                .t("未能保留原窗格", "Could not preserve the original pane"),
                            reason,
                        );
                    }
                }
                Event::Kept(id) => {
                    self.state.closing_empty.remove(&id);
                }
                Event::Closed(id, target) => {
                    self.state.closing_empty.remove(&id);
                    if self
                        .state
                        .panes
                        .get(&id)
                        .is_some_and(|p| self.target(p) == target)
                    {
                        self.forget(id);
                        self.save_workspace();
                    }
                }
                Event::RemovalFinished(id, result) => {
                    self.workspace_ui.finish_removal();
                    let chinese = self.state.settings.zh();
                    let t = |zh: &'static str, en: &'static str| if chinese { zh } else { en };
                    if let Err(error) = result {
                        let msg = t(
                            "未能结束全部会话，未完成的条目已保留。",
                            "Could not end all sessions. Remaining entries were kept.",
                        );
                        self.failure(msg, error);
                    } else if self.state.spaces.iter().any(|p| p.id == id)
                        && !self.state.remove_project(id)
                    {
                        self.notice(t(
                            "项目中还有会话，已保留项目。",
                            "Project kept because it still contains sessions.",
                        ));
                    } else if self.state.panes.contains_key(&id) {
                        self.notice(t(
                            "会话已变化，未移除当前条目。",
                            "Session changed. The current entry was kept.",
                        ));
                    }
                    self.focus = self.state.auto_focus_target();
                    self.save_workspace();
                }
                Event::WindowClose(id, target, result) => self.close_result(id, target, result),
                Event::Agents(host, result) => {
                    let refresh = self.refreshing_agents.remove(&host);
                    if self.online(host)
                        && let Some(h) = self.state.settings.hosts.iter_mut().find(|h| h.id == host)
                    {
                        let one_host = self.connected.len() == 1;
                        if refresh
                            && result.is_err()
                            && matches!(self.available.get(&host), Some(Ok(_)))
                        {
                            self.notice(self.state.settings.t(
                                "重新检测失败，已保留上次结果。",
                                "Detection failed. Keeping the previous results.",
                            ));
                        } else {
                            let success = result.is_ok();
                            record_probe(&mut self.available, h, result);
                            if refresh && one_host && success {
                                self.success(
                                    self.state
                                        .settings
                                        .t("智能体检测完成", "Agent detection complete"),
                                );
                            }
                        }
                    }
                }
                Event::Offline(e) => {
                    let issue = Offline::classify(&e);
                    if self.offline != Some(issue) {
                        self.offline = Some(issue);
                        self.offline_expanded = false;
                    }
                    self.connected.clear();
                    self.available.clear();
                    self.refreshing_agents.clear();
                    for id in self.attached.drain() {
                        conversation::detach(&mut self.conversation_ui, id);
                    }
                    self.attaching.clear();
                }
                Event::LaunchFailed(id, error) => {
                    self.launching.remove(&id);
                    if self.state.closed.contains(&id) {
                        self.state.forget(id);
                        self.save_workspace();
                    }
                    if !self.service_offline() {
                        self.failure(
                            self.state
                                .settings
                                .t("无法启动会话", "Could not start the session"),
                            error,
                        );
                    }
                }
                Event::InvalidPath(id, path) => {
                    self.launching.remove(&id);
                    if self.state.closed.contains(&id) {
                        self.state.forget(id);
                        self.save_workspace();
                    }
                    self.failure(
                        self.state
                            .settings
                            .t("工作目录不存在", "Working directory not found"),
                        path,
                    );
                }
                Event::ConnectFailed(host, reason) => {
                    if let Some(h) = self.host(host) {
                        let s = &self.state.settings;
                        let message = if s.zh() {
                            format!("无法连接主机「{}」", h.name)
                        } else {
                            format!("Cannot connect to {}", h.name)
                        };
                        self.notify(Notice::new(NoticeKind::Error, message).detail(reason));
                    }
                }
                Event::Failed(e) if e.starts_with("configure:") && self.state.settings.zh() => {
                    self.notice(match e.trim_start_matches("configure: ") {
                        "Codex conversation still in use" => {
                            "其他窗口仍在使用这条对话，未更改设置。请先关闭占用它的窗口。"
                        }
                        "Finish the current prompt first" => "请先处理终端内的草稿或待确认项。",
                        "Waiting for Codex session identity" => "Codex 仍在启动，请稍后再试。",
                        "Unsupported model or reasoning effort" => "当前模型不支持所选推理强度。",
                        "Session changed or busy" | "Session changed during model selection" => {
                            "会话正在运行或已变化，未应用设置。"
                        }
                        _ => "未能应用会话设置，请检查智能体是否支持所选选项。",
                    });
                }
                Event::Failed(e) if e == "Claude Code folder prompt changed" => {
                    self.notice(self.state.settings.t(
                        "文件夹确认状态已变化，请重新查看 Claude Code 的提示。",
                        "The folder prompt changed. Review the current Claude Code prompt.",
                    ));
                }
                Event::Failed(e) if e == "Herdr is offline" && self.service_offline() => {}
                Event::Failed(e) => {
                    let s = &self.state.settings;
                    let title = match e.as_str() {
                        "Remote host is offline or has changed" => s.t(
                            "远程主机已断开或配置已更改。",
                            "The remote host is offline or has changed.",
                        ),
                        "The terminal has closed or changed" => {
                            s.t("终端已关闭或已更换。", "The terminal closed or changed.")
                        }
                        "The agent is no longer running in this terminal" => s.t(
                            "这个终端中的智能体已停止。",
                            "The agent in this terminal has stopped.",
                        ),
                        _ if e.starts_with("configure:") => {
                            s.t("未能应用会话设置", "Could not apply session settings")
                        }
                        _ => s.t("终端操作失败", "Terminal operation failed"),
                    };
                    self.failure(title, e);
                }
                Event::Attached(id, w, h) => {
                    self.attaching.remove(&id);
                    if self
                        .state
                        .panes
                        .get(&id)
                        .is_some_and(|p| self.online(p.host))
                    {
                        self.attached.insert(id);
                        self.retry.remove(&id);
                        conversation::reset(&mut self.conversation_ui, id, w, h);
                        // A persisted chat draft can be a mirror of text still
                        // in the PTY. Rebuild its baseline after reconnecting.
                        if let Some(p) = self.state.panes.get_mut(&id)
                            && !p.cli
                            && !p.shell
                            && p.host == 0
                            && p.recipient.is_none()
                            && matches!(p.kind, Kind::Codex | Kind::Claude | Kind::Pi)
                            && !p.draft.is_empty()
                            && p.mirror.original.is_none()
                        {
                            p.mirror.pending = true;
                            conversation::begin_handoff(&mut self.conversation_ui, id);
                        }
                        if let Some(&(cols, rows)) = self.sizes.get(&id).filter(|s| **s != (w, h)) {
                            self.backend.input(Input::Resize(id, cols, rows));
                        }
                    } else {
                        self.backend.input(Input::Detach(id));
                    }
                }
                Event::Detached(id) => {
                    self.attaching.remove(&id);
                    self.attached.remove(&id);
                    conversation::detach(&mut self.conversation_ui, id);
                    self.retry
                        .insert(id, Instant::now() + Duration::from_secs(2));
                    self.backend.request(Request::Refresh);
                }
                Event::Output(id, data) => {
                    if self.attached.contains(&id) {
                        conversation::ingest(&mut self.conversation_ui, id, &data);
                    }
                }
            }
            if start.elapsed() > Duration::from_millis(6) {
                ctx.request_repaint();
                break;
            }
        }
        let mut visible = if self.workspace_ui.stacked {
            self.state.active.into_iter().collect()
        } else {
            self.layout().map(|l| l.leaves()).unwrap_or_default()
        };
        // A selector keeps its ID on launch. Subscribe only once the slot
        // represents a live terminal, even when the layout itself is unchanged.
        visible
            .retain(|id| self.state.panes.contains_key(id) || self.state.children.contains_key(id));
        // The reader follows the parent log while showing a child. Retain
        // the same parent UI cache so Back never waits for another message.
        let parents = visible
            .iter()
            .filter_map(|id| self.state.children.get(id).map(|c| c.parent))
            .collect::<Vec<_>>();
        for parent in parents {
            if !visible.contains(&parent) {
                visible.push(parent);
            }
        }
        if visible != self.visible {
            for id in &self.visible {
                if !visible.contains(id) {
                    conversation::remove(&mut self.conversation_ui, *id);
                }
            }
            let watch = visible.iter().find_map(|id| {
                let child = self.state.children.get(id)?;
                let p = self.state.panes.get(&child.parent)?;
                Some(crate::transcripts::children::Watch {
                    window: *id,
                    address: p.address.clone(),
                    created: p.created_ms,
                    key: child.key.clone(),
                })
            });
            let targets = visible
                .iter()
                .filter_map(|id| self.state.panes.get(id))
                .map(|p| (p.address.clone(), p.created_ms))
                .collect::<Vec<_>>();
            self.backend.request(Request::Visible(targets, watch));
            self.visible = visible.clone();
        }
        self.attached.retain(|id| {
            if visible.contains(id) {
                true
            } else {
                self.backend.input(Input::Detach(*id));
                conversation::remove(&mut self.conversation_ui, *id);
                false
            }
        });
        for id in visible {
            self.attach(id);
        }
        let focus = if self.blocked() || !ctx.input(|i| i.focused) {
            None
        } else {
            self.state
                .active
                .filter(|id| self.state.panes.contains_key(id))
        };
        if self.last_focus != focus {
            self.last_focus = focus;
            self.backend.input(Input::Focus(focus));
        }
    }
}

#[cfg(test)]
mod discovery_tests {
    use super::*;
    #[test]
    fn empty_probe_preserves_saved_agent_for_retry() {
        let mut host = crate::settings::Settings::default().hosts.remove(0);
        host.agent = Some(Kind::Pi);
        let mut available = HashMap::new();
        record_probe(&mut available, &mut host, Ok(vec![]));
        assert_eq!(host.agent, Some(Kind::Pi));
    }

    #[test]
    fn failed_probe_finishes_without_losing_default_and_can_retry() {
        let mut host = crate::settings::Settings::default().hosts.remove(0);
        host.agent = Some(Kind::Claude);
        let mut available = HashMap::new();
        record_probe(&mut available, &mut host, Err("unavailable".into()));
        assert!(available[&host.id].is_err());
        assert_eq!(host.agent, Some(Kind::Claude));
        available.remove(&host.id);
        record_probe(
            &mut available,
            &mut host,
            Ok(vec![Kind::Codex, Kind::Claude]),
        );
        assert_eq!(
            available[&host.id].as_deref().unwrap(),
            [Kind::Codex, Kind::Claude]
        );
        assert_eq!(host.agent, Some(Kind::Claude));
        record_probe(&mut available, &mut host, Ok(vec![Kind::Pi]));
        assert_eq!(host.agent, Some(Kind::Pi));
    }
}

#[cfg(test)]
mod continuity_tests {
    use super::*;
    const LOG: &str = "2f77965d-c02a-4ad7-bebb-14634b26ef4f";
    #[test]
    fn desktop_skipping_two_switches_preserves_layout_and_recipient() {
        let mut state = State::default();
        let first = state.next_id();
        for (i, kind) in [(first, Kind::Codex), (state.next_id(), Kind::Pi)] {
            state.place(
                Pane {
                    id: i,
                    host: 0,
                    address: format!("t{i}"),
                    launch_id: (i == first).then(|| LOG.into()),
                    created_ms: i,
                    codex_thread: None,
                    cwd: "/work".into(),
                    title: kind.name().into(),
                    kind,
                    status: Status::Idle,
                    waiting: None,
                    cli: false,
                    read: false,
                    renamed: false,
                    draft: "keep".into(),
                    mirror: Default::default(),
                    references: Vec::new(),
                    recipient: (i != first).then_some(first),
                    shell: false,
                },
                None,
                (i != first).then_some((first, Axis::X)),
            );
        }
        state.active = Some(first);
        state.zoom = Some(first);
        let mut state: State =
            serde_json::from_slice(&serde_json::to_vec(&state).unwrap()).unwrap();
        let mut next = Terminal {
            address: "t9".into(),
            created_ms: 9,
            agent: Some("codex".into()),
            ..Default::default()
        };
        for (k, v) in [
            ("stoat-log", LOG),
            ("stoat-agent", "codex"),
            ("stoat-previous", "t8"),
            ("stoat-previous-ms", "8"),
        ] {
            next.labels.insert(k.into(), v.into());
        }
        assert_eq!(state.follow_replacements(&[next]), [first]);
        assert_eq!(state.panes[&first].address, "t9");
        assert_eq!(state.panes[&first].draft, "keep");
        assert_eq!(state.panes[&2].recipient, Some(first));
        assert_eq!(state.layout(first).unwrap().leaves(), [first, 2]);
        assert_eq!(state.active, Some(first));
        assert_eq!(state.zoom, Some(first));
    }
}
