//! Reconcile live Herdr terminal identities with the local layout. Terminal
//! addresses can be reused after a daemon restart, so creation time matters.
use super::*;
use stoat_herdr::{Snapshot, Terminal};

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
impl App {
    pub fn host(&self, id: u64) -> Option<&Host> {
        self.state.settings.hosts.iter().find(|h| h.id == id)
    }
    pub fn online(&self, host: u64) -> bool {
        self.connected.contains(&host)
    }
    pub fn discovering(&self, host: u64) -> bool {
        self.online(host) && !self.available.contains_key(&host)
    }
    pub fn agents(&self, host: u64) -> Vec<Kind> {
        self.available.get(&host).cloned().unwrap_or_default()
    }
    pub fn reconnect(&mut self, id: u64) {
        if self.online(id) {
            self.available.remove(&id);
            self.backend.request(Request::Discover(id, machine(id)));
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
        for p in self.state.panes.values().filter(|p| p.host == id) {
            self.backend.input(Input::Detach(p.id));
            self.attached.remove(&p.id);
            self.attaching.remove(&p.id);
            conversation::detach(&mut self.conversation_ui, p.id);
        }
    }
    pub fn remove_host(&mut self, id: u64) {
        if id == 0 {
            return;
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
        self.state.settings.hosts.retain(|h| h.id != id);
        self.available.remove(&id);
    }
    fn forget(&mut self, id: u64) {
        let was_active = self.state.active == Some(id);
        self.preserving.remove(&id);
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
        if self.close_pending.is_some_and(|(pane, _)| pane == id) {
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
        let id = self.state.next_id();
        let kind = launch
            .as_ref()
            .map(|s| s.kind)
            .or_else(|| t.agent.as_deref().and_then(Kind::parse))
            .unwrap_or(Kind::Terminal);
        let split = launch
            .as_ref()
            .and_then(|s| s.split)
            .or_else(|| self.split_source(&t, host));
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
            title: pane_title(&t, kind),
            created_ms: t.created_ms,
            codex_thread: t.thread.clone(),
            cli,
            read: false,
            renamed: false,
            status: state_of(&t),
            draft: String::new(),
            mirror: Default::default(),
            recipient: None,
            shell: kind == Kind::Terminal,
        };
        self.sizes
            .insert(id, (t.cols.clamp(1, 1000), t.rows.clamp(1, 500)));
        self.state
            .place(pane, launch.as_ref().and_then(|s| s.space), split);
        if launch.is_some() {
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
        let Some((s, t)) = self.state.locate(id) else {
            return;
        };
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
        prior.codex_thread = original
            .thread
            .clone()
            .or_else(|| original.labels.get("stoat-thread").cloned());
        prior.mirror = Default::default();
        prior.status = state_of(&original);
        if !prior.renamed && prior.codex_thread.is_none() {
            prior.title = Kind::Codex.name().to_owned();
        }
        self.state.spaces[s].tabs[t].replace_pane(id, prior.id);
        self.sizes
            .insert(prior.id, (original.cols.max(1), original.rows.max(1)));
        for pane in self.state.panes.values_mut() {
            if pane.recipient == Some(id) {
                pane.recipient = Some(prior.id);
            }
        }
        self.state.panes.insert(prior.id, prior);
        let mut resumed = self.state.panes.remove(&id).unwrap();
        resumed.codex_thread = Some(history.id.clone());
        resumed.cwd = history.cwd.clone();
        resumed.title = pane_title(&live, Kind::Codex);
        resumed.renamed = false;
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
        self.offline = None;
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
                self.notice(format!(
                    "{} · {}",
                    h.name,
                    self.state.settings.t("已连接", "Connected")
                ));
            }
            self.available.remove(&host);
            self.backend.request(Request::Discover(host, machine(host)));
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
            if let Some(prior) = t.previous()
                && let Some(id) = existing.remove(&prior)
            {
                self.backend.input(Input::Detach(id));
                self.attached.remove(&id);
                self.attaching.remove(&id);
                self.retry.remove(&id);
                self.visible.retain(|v| *v != id);
                conversation::detach(&mut self.conversation_ui, id);
                let p = self.state.panes.get_mut(&id).unwrap();
                p.mirror = Default::default();
                p.address = t.address.clone();
                p.created_ms = t.created_ms;
                existing.insert((p.address.clone(), p.created_ms), id);
            }
            let Some(id) = existing.remove(&(t.address.clone(), t.created_ms)) else {
                self.created(t, None);
                continue;
            };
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
            if let Some(kind) = t.agent.as_deref().and_then(Kind::parse) {
                p.kind = kind;
            } else if p.shell || t.foreground.is_some() {
                p.shell = true;
                p.kind = Kind::Terminal;
                p.cli = true;
            }
            let status = state_of(&t);
            if p.status != status {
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
        for id in existing.into_values() {
            if self
                .state
                .panes
                .get(&id)
                .is_some_and(|p| self.online(p.host))
            {
                self.forget(id);
            }
        }
        for s in &mut self.state.spaces {
            if let Some(pane) = s
                .tabs
                .first()
                .and_then(|l| l.leaves().first().copied())
                .and_then(|id| self.state.panes.get(&id))
                && s.path != pane.cwd
            {
                s.path = pane.cwd.clone();
                if !s.name_locked {
                    s.name = model::directory_name(&s.path);
                }
            }
        }
        if self.state.active.is_none() && self.state.settings.restore {
            self.state.active = self.state.panes.keys().next().copied();
            self.focus = self.state.auto_focus_target();
        }
    }
    pub(super) fn pump(&mut self, ctx: &Context) {
        let start = Instant::now();
        while let Ok(e) = self.backend.events.try_recv() {
            match e {
                Event::Snapshot(s) => self.reconcile(s),
                Event::Submitted(id, created) => {
                    if let Some(p) = self.state.panes.get_mut(&id)
                        && p.created_ms == created
                    {
                        p.mirror.original = None;
                    }
                }
                Event::Configured(id) => {
                    self.configuring.remove(&id);
                }
                Event::Choices(address, created, choices) => {
                    if let Some(p) = self.state.panes.values().find(|p| {
                        self.visible.contains(&p.id)
                            && p.address == address
                            && p.created_ms == created
                    }) {
                        conversation::choices(&mut self.conversation_ui, p.id, choices);
                    }
                }
                Event::Transcript(address, created, entries) => {
                    if let Some(p) = self.state.panes.values().find(|p| {
                        self.visible.contains(&p.id)
                            && p.address == address
                            && p.created_ms == created
                    }) {
                        conversation::transcript(&mut self.conversation_ui, p.id, entries);
                    }
                }
                Event::Created(spec, t) => {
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
                        self.notice(format!(
                            "{} {reason}",
                            self.state
                                .settings
                                .t("未能保留原窗格。", "Could not preserve the original pane.")
                        ));
                    }
                }
                Event::Closed(id) => self.forget(id),
                Event::ConfirmClose(id, draft) => {
                    if self.state.panes.contains_key(&id) {
                        self.close_pending = Some((id, draft));
                    }
                }
                Event::Agents(host, list) => {
                    if let Some(h) = self.state.settings.hosts.iter_mut().find(|h| h.id == host) {
                        if list.len() == 1 {
                            h.agent = Some(list[0]);
                        } else if h.agent.is_some_and(|k| !list.contains(&k)) {
                            h.agent = None;
                        }
                        self.available.insert(host, list);
                    }
                }
                Event::Offline(e) => {
                    self.offline = Some(e);
                    self.connected.clear();
                    for id in self.attached.drain() {
                        conversation::detach(&mut self.conversation_ui, id);
                    }
                    self.attaching.clear();
                }
                Event::InvalidPath(path) => self.notice(format!(
                    "{} {path}",
                    self.state.settings.t("目录不存在", "Directory not found")
                )),
                Event::Failed(e) if e.starts_with("configure:") && self.state.settings.zh() => {
                    self.notice(match e.trim_start_matches("configure: ") {
                        "Codex conversation still in use" => {
                            "其他窗口仍在使用这条对话，未更改模型。请先关闭占用它的窗口。"
                        }
                        "Finish the current prompt first" => "请先处理终端内的草稿或待确认项。",
                        "Waiting for Codex session identity" => "Codex 仍在启动，请稍后再试。",
                        "Unsupported model or reasoning effort" => "当前模型不支持所选推理强度。",
                        "Session changed or busy" | "Session changed during model selection" => {
                            "会话正在运行或已变化，未应用设置。"
                        }
                        _ => "未能应用模型或推理强度设置，请检查智能体状态。",
                    });
                }
                Event::Failed(e) => self.notice(e),
                Event::Rejected(id, to, text, error) => {
                    let reason =
                        if error.starts_with("draft:") {
                            self.state.settings.t(
                            "终端草稿与当前消息不一致。请到终端核对，当前草稿已保留。",
                            "Check the draft in the terminal first. Your chat draft is saved.",
                        ).to_owned()
                        } else if error.starts_with("blocked:") {
                            self.state.settings.t(
                            "请先在目标终端处理当前提示。当前草稿已保留。",
                            "Finish the prompt in the target terminal first. Your draft is saved.",
                        ).to_owned()
                        } else {
                            error
                        };
                    self.reject(id, to, text, reason)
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
        let visible = if self.workspace_ui.stacked {
            self.state.active.into_iter().collect()
        } else {
            self.layout().map(|l| l.leaves()).unwrap_or_default()
        };
        if visible != self.visible {
            for id in &self.visible {
                if !visible.contains(id) {
                    conversation::remove(&mut self.conversation_ui, *id);
                }
            }
            self.backend.request(Request::Visible(
                visible
                    .iter()
                    .filter_map(|id| self.state.panes.get(id))
                    .map(|p| (p.address.clone(), p.created_ms))
                    .collect(),
            ));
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
            self.state.active
        };
        if self.last_focus != focus {
            self.last_focus = focus;
            self.backend.input(Input::Focus(focus));
        }
    }
}
