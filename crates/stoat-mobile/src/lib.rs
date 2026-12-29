//! Native mobile shells exchange UTF-8 JSON with this shared Rust controller.
//! Polling drives refresh only while a shell is in the foreground. All remote
//! work, including initial authorization, runs outside the caller's thread.
mod account;
mod delivery;
mod ffi;
pub mod model;
mod recovery;
mod renewal;
mod schedule;
mod storage;
mod sync;
mod terminal;
mod worker;

use delivery::{Outcome, Receipts};
use model::{Command, Entry, Session, View};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::mpsc::TryRecvError,
    time::{Duration, Instant},
};
use stoat_link::{
    CloseInput, ClosePrompt, Pane, PaneId, Request, Response,
    continuity::{self, Identity},
};
use storage::{Local, Store};
use terminal::Terminal;
use worker::{Reply, Start, Task, Worker};
use zeroize::{Zeroize, Zeroizing};

const MAX_MESSAGE: usize = 96 * 1024;
const MAX_INPUT: usize = 512 * 1024;
fn key(p: &Pane) -> String {
    pane_key(&p.id, p.agent.as_deref())
}
fn pane_key(id: &PaneId, agent: Option<&str>) -> String {
    format!(
        "{}:{}:{}",
        id.address,
        id.created_ms,
        agent.unwrap_or("terminal")
    )
}
fn host(p: &PaneId) -> &str {
    p.address.split_once('/').map_or("", |(name, _)| name)
}
fn status(value: &str) -> &'static str {
    match value {
        "working" | "running" => "running",
        "blocked" | "waiting" => "waiting",
        "done" | "completed" => "done",
        "error" | "failed" => "error",
        _ => "idle",
    }
}
fn as_entry(item: stoat_link::Entry) -> Entry {
    use stoat_link::Entry::*;
    let (role, text, detail) = match item {
        User(text) => ("user", text, String::new()),
        Thinking(text) => ("thinking", text, String::new()),
        Reply(text) => ("reply", text, String::new()),
        Tool { command, output } => ("tool", command, output),
        File { path, diff } => ("file", path, diff),
    };
    let counts = if role == "file" {
        stoat_link::diff::counts(&detail)
    } else {
        None
    };
    Entry {
        role: role.into(),
        text,
        detail,
        added: counts.map(|v| v.0),
        removed: counts.map(|v| v.1),
    }
}

pub struct Mobile {
    account: account::Session,
    sync: sync::Sync,
    name: String,
    chinese: bool,
    pending_relay: Option<Zeroizing<String>>,
    renewal: Option<renewal::Pending>,
    relay_expiry: Option<u64>,
    relay_config: Option<Zeroizing<String>>,
    worker: Option<Worker>,
    monitor: stoat_link::LinkMonitor,
    next_observation: Instant,
    receipts: Receipts,
    secret: Zeroizing<String>,
    store: Store,
    local: Local,
    data: View,
    sessions: Vec<Session>,
    panes: HashMap<String, PaneId>,
    query: String,
    terminal: Terminal,
    desired: (u16, u16),
    attached: String,
    next_list: Instant,
    next_read: Instant,
    screen_at: Option<Instant>,
    idle_polls: u8,
    input_until: Instant,
    #[cfg(test)]
    one_way: Duration,
    refresh_pending: bool,
    read_pending: bool,
    mutation_pending: bool,
    close_guard: bool,
    reconnect_at: Option<Instant>,
    failures: u32,
    suspended: bool,
    request_at: Instant,
}

impl Mobile {
    pub fn new(dir: PathBuf, name: &str) -> Self {
        let account = account::Session::new(&dir);
        let (store, mut local) = Store::load(dir);
        local.recover_submissions();
        if !local.prefs.restore {
            local.active.clear();
        }
        let mut name: String = name
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(48)
            .collect();
        while name.len() > 64 {
            name.pop();
        }
        if name.is_empty() {
            name = "Stoat".into();
        }
        let data = View {
            connection: "unpaired".into(),
            cursor: -1,
            prefs: local.prefs.clone(),
            ..Default::default()
        };
        Self {
            name,
            chinese: true,
            account,
            sync: sync::Sync::new(local.sync.clone()),
            pending_relay: None,
            renewal: None,
            relay_expiry: None,
            relay_config: None,
            worker: None,
            monitor: Default::default(),
            next_observation: Instant::now(),
            receipts: Receipts::default(),
            secret: Zeroizing::default(),
            store,
            local,
            data,
            sessions: vec![],
            panes: HashMap::new(),
            query: String::new(),
            terminal: Terminal::new(48, 28),
            desired: (48, 28),
            attached: String::new(),
            next_list: Instant::now(),
            next_read: Instant::now(),
            screen_at: None,
            idle_polls: 0,
            input_until: Instant::now(),
            #[cfg(test)]
            one_way: Duration::ZERO,
            refresh_pending: false,
            read_pending: false,
            mutation_pending: false,
            close_guard: false,
            reconnect_at: None,
            failures: 0,
            suspended: false,
            request_at: Instant::now(),
        }
    }

    /// Each command returns a snapshot. The optional credential in this
    /// snapshot is consumed once by the system keychain adapter.
    pub fn call(&mut self, input: &str) -> String {
        self.late_receipts();
        let cmd = if input.len() <= MAX_INPUT {
            serde_json::from_str::<model::Envelope>(input).ok()
        } else {
            None
        };
        let revision = cmd.as_ref().and_then(|e| {
            if matches!(
                e.command,
                Command::Poll
                    | Command::Write { .. }
                    | Command::Resize { .. }
                    | Command::NetworkChange
            ) {
                e.if_revision
            } else {
                None
            }
        });
        // Target the pane that was actually on screen when the command was
        // issued. A pending refresh must never redirect text to its successor.
        if let Some(input) = cmd {
            let stale = match &input.expected {
                Some(id) => *id != self.data.active,
                None => matches!(input.command, Command::Close { confirmed: true }),
            };
            let changed_recipient = input.expected_recipient.as_ref().is_some_and(|target| {
                self.local
                    .panes
                    .get(&self.data.active)
                    .is_none_or(|p| p.recipient != *target)
            });
            if stale || changed_recipient {
                if let (Some(id), Command::Draft { text }) = (input.expected, input.command) {
                    if text.len() <= MAX_MESSAGE
                        && self.panes.contains_key(&id)
                        && let Some(p) = self.local.panes.get_mut(&id)
                    {
                        // A keyboard edit can be queued while a receipt clears
                        // its original addressee. Never redirect it to this pane.
                        if let Some(expected) = input.expected_recipient.as_ref()
                            && p.recipient != *expected
                            && (!p.draft.is_empty() || !p.recipient.is_empty())
                        {
                            self.error(
                                "收件人已变化，请核对草稿。",
                                "Recipient changed. Check your draft.",
                            );
                        } else {
                            if let Some(expected) = input.expected_recipient {
                                p.recipient = expected;
                            }
                            p.mirror.pending = false;
                            if p.draft != text {
                                p.submitted = None;
                            }
                            p.draft = text;
                            self.store.draft(&self.local);
                            self.changed();
                        }
                    }
                } else {
                    self.error(
                        "当前会话已变化，请重新确认。",
                        "The conversation changed. Check the active pane and try again.",
                    );
                }
            } else {
                self.command(input.command);
            }
        } else {
            self.error("无效的操作。", "Invalid command.");
        }
        self.receive();
        self.sync_poll();
        self.tick();
        if self.store.failed() {
            self.error("未能保存本机偏好。", "Could not save local preferences.");
        }
        let busy = self.mutation_pending
            || matches!(self.data.connection.as_str(), "connecting" | "pairing");
        let ready = self.can_write();
        if busy != self.data.busy || ready != self.data.terminal_ready {
            self.data.busy = busy;
            self.data.terminal_ready = ready;
            self.changed();
        }
        self.observe_link();
        self.data.link_wake_ms = self.link_wake();
        if self.renewal.is_none()
            && self.data.connection != "relay_expired"
            && let Some(ms) = self.data.link_wake_ms.filter(|t| *t > 0)
            && let Some(deadline) = self.relay_expiry
        {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default();
            let remaining = Duration::from_secs(deadline).saturating_sub(now);
            self.data.link_wake_ms = Some((ms as u128).min(remaining.as_millis()).max(1) as u64);
        }
        if revision == Some(self.data.revision)
            && self.account.request().is_none()
            && self.data.secret.is_empty()
            && !self.data.forget_secret
            && self.data.confirm_close.is_empty()
        {
            return match self.data.link_wake_ms {
                Some(ms) => format!(r#"{{"unchanged":true,"link_wake_ms":{ms}}}"#),
                None => r#"{"unchanged":true}"#.into(),
            };
        }
        self.data.retry_at_ms = self.reconnect_at.map(|at| {
            let now = std::time::SystemTime::now();
            let time = now + at.saturating_duration_since(Instant::now());
            time.duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64
        });
        self.data.official_relay = stoat_link::STOAT_RELAY.is_none();
        self.data.retrying = self.reconnect_at.is_some()
            || (self.failures > 0
                && self.data.connection == "connecting"
                && self.renewal.is_none());
        self.data.relay_updating = self.renewal.is_some();
        self.data.account = self.account.view(self.chinese_ui());
        self.data.account_vault = self.account.request();
        self.data.sync_signed_in = self.account.account().is_some();
        self.data.cloud = self
            .data
            .sync_signed_in
            .then(|| self.sync.view(self.chinese_ui()));
        let login = self.account.login();
        self.data.sync_login = login.map(|l| l.url.clone()).unwrap_or_default();
        self.data.sync_check = login.map(|l| l.check.clone()).unwrap_or_default();
        self.data.prefs = self.local.prefs.clone();
        self.data.sessions = self.filtered();
        self.data.delivery = self.review().cloned();
        self.data.draft.clear();
        self.data.recipient.clear();
        if let Some(p) = self.local.panes.get(&self.data.active) {
            self.data.draft.clone_from(&p.draft);
            self.data.recipient.clone_from(&p.recipient);
        }
        if self.data.terminal {
            self.data.entries = Vec::new();
        } else {
            self.data.screen.clear();
            self.data.cursor = -1;
            self.data.runs.clear();
        }
        let output = serde_json::to_string(&self.data).expect("view contains JSON primitives");
        self.data.secret.zeroize();
        self.data.relay_save = None;
        self.data.forget_secret = false;
        self.data.confirm_close.clear();
        self.data.close_prompt = None;
        output
    }

    fn can_write(&self) -> bool {
        self.data.terminal
            && !self.attached.is_empty()
            && self.attached == self.data.active
            && self.data.connection == "connected"
            && self
                .sessions
                .iter()
                .any(|s| s.id == self.attached && s.online)
    }
    fn filtered(&self) -> Vec<Session> {
        if self.query.trim().is_empty() {
            return self.sessions.clone();
        }
        let q = self.query.to_lowercase();
        self.sessions
            .iter()
            .filter(|p| {
                let host_label = self
                    .data
                    .hosts
                    .iter()
                    .find(|h| h.name == p.host)
                    .map_or("", |h| h.label.as_str());
                let label = format!(
                    "{} {} {} {} {} {}",
                    p.host, host_label, p.title, p.cwd, p.kind, self.data.computer
                )
                .to_lowercase();
                q.split_whitespace().all(|term| label.contains(term))
            })
            .cloned()
            .collect()
    }

    fn changed(&mut self) {
        self.data.revision = self.data.revision.wrapping_add(1);
    }
    fn save(&mut self) {
        self.store.changed(&self.local);
        self.changed();
    }
    fn chinese_ui(&self) -> bool {
        self.local.prefs.language == "zh" || self.local.prefs.language == "auto" && self.chinese
    }
    fn error(&mut self, zh: &str, en: &str) {
        self.data.error = if self.chinese_ui() { zh } else { en }.to_owned();
        self.changed();
    }
    fn queue(&mut self, tag: Task, req: Request) -> bool {
        if !tag.background()
            && (self.data.connection != "connected"
                || (!matches!(tag, Task::Launch(_))
                    && !self
                        .sessions
                        .iter()
                        .any(|s| s.id == self.data.active && s.online)))
        {
            self.error(
                "会话已离线，请先重新连接。",
                "Session offline. Reconnect before continuing.",
            );
            return false;
        }
        let writing = matches!(tag, Task::Write(_));
        let mutation = !tag.background() && !writing;
        if mutation && self.mutation_pending {
            return false;
        }
        if !self.worker.as_ref().is_some_and(|w| w.queue(tag, req)) {
            if writing {
                self.error(
                    "终端未接收这次输入，请核对后再输入。",
                    "Terminal input could not be queued. Check the screen before typing again.",
                );
                return false;
            }
            self.error(
                "连接尚未就绪，请稍后重试。",
                "Connection not ready. Try again shortly.",
            );
            return false;
        }
        self.request_at = Instant::now();
        if mutation {
            self.mutation_pending = true;
            self.data.error.clear();
        }
        true
    }
    fn start(&mut self, start: Start) {
        self.stop_worker();
        self.data.connection = if matches!(start, Start::Pair { .. }) {
            "pairing"
        } else {
            "connecting"
        }
        .into();
        self.data.error.clear();
        self.data.verification.clear();
        self.request_at = Instant::now();
        self.worker = Some(Worker::new(
            start,
            #[cfg(test)]
            self.one_way,
        ));
        self.changed();
    }
    fn stop_worker(&mut self) {
        self.interrupt_send();
        self.close_guard = false;
        self.data.recoverable.clear();
        self.data.preview = None;
        self.worker = None;
        self.monitor = Default::default();
        if self.renewal.take().is_some() {
            self.data.secret.zeroize();
            self.data.relay_save = None;
        }
        self.reconnect_at = None;
        self.attached.clear();
        self.refresh_pending = false;
        self.read_pending = false;
        self.mutation_pending = false;
        self.data.verification.clear();
        for p in &mut self.sessions {
            p.online = false;
        }
        for h in &mut self.data.hosts {
            h.online = false;
        }
    }
    fn unpair(&mut self, revoked: bool) {
        if !revoked && let Some(worker) = &self.worker {
            worker.revoke();
        }
        self.stop_worker();
        self.pending_relay = None;
        self.relay_expiry = None;
        self.relay_config = None;
        self.secret.zeroize();
        self.data.secret.zeroize();
        self.local.clear();
        self.receipts = Receipts::default();
        self.query.clear();
        self.sessions.clear();
        self.panes.clear();
        self.terminal = Terminal::new(self.desired.0, self.desired.1);
        self.data = View {
            connection: if revoked { "revoked" } else { "unpaired" }.into(),
            cursor: -1,
            forget_secret: true,
            sync_status: std::mem::take(&mut self.data.sync_status),
            sync_preview: std::mem::take(&mut self.data.sync_preview),
            revision: self.data.revision,
            ..Default::default()
        };
        self.failures = 0;
        self.save();
    }
    fn failed(&mut self, reason: &str) {
        let code = reason.split(':').next().unwrap_or("");
        if self.renewal.is_some() && code != "revoked" {
            self.cancel_renewal();
            self.error(
                "未能更新中继。请核对电脑、令牌和证书，原配对已保留。",
                "Relay update failed. Check the computer, token and certificate. Your pairing is unchanged.",
            );
            return;
        }
        match code {
            "revoked" => {
                self.unpair(true);
                self.error(
                    "电脑已撤销此设备的访问权限。",
                    "This device was revoked by the computer.",
                );
            }
            _ if self.data.connection == "pairing" => {
                self.stop_worker();
                self.data.connection = "unpaired".into();
                match code {
                    "denied" => {
                        self.error("电脑拒绝了本次配对。", "Pairing declined by the computer.")
                    }
                    "expired" => self.error(
                        "配对码已失效，请在电脑上重新生成。",
                        "This code has expired. Generate a new code on the computer.",
                    ),
                    "invalid" => self.error("无法识别配对码。", "Invalid pairing code."),
                    _ => self.error(
                        "未能连接电脑，请检查网络和配对码。",
                        "Could not reach the computer. Check the network and pairing code.",
                    ),
                }
            }
            "expired" => {
                // Private relay expiry is not a desktop revocation. Keep the
                // device identity, drafts, and unconfirmed delivery records.
                self.stop_worker();
                self.data.connection = "relay_expired".into();
                self.changed();
            }
            "invalid" | "denied" if self.data.connection == "connecting" => {
                self.stop_worker();
                self.data.connection = "unavailable".into();
                self.changed();
            }
            "configure" => self.error(
                "未能更改模型或推理强度。请确保当前会话空闲且终端没有草稿。",
                "Could not apply settings. Check that the session is idle and has no terminal draft.",
            ),
            "editor" => self.error(
                "无法确认终端输入框是否为空。草稿已保留，请到终端核对后发送。",
                "Check the terminal input before sending. Your draft is saved.",
            ),
            "draft" => self.error(
                "原生终端保留了未发送的文字。请切换到终端确认后再发送。",
                "The terminal has unsent text. Review it in terminal view before sending.",
            ),
            "blocked" => self.error(
                "智能体正在等待操作，请切换到终端处理。",
                "The agent needs input. Open the terminal to continue.",
            ),
            "offline" | "timeout" => {
                self.stop_worker();
                self.data.connection = "offline".into();
                self.failures = self.failures.saturating_add(1);
                self.reconnect_at =
                    Some(Instant::now() + Duration::from_secs(1 << self.failures.min(5)));
                // A retrying connection is a persistent status, not a modal error.
                self.changed();
            }
            _ => {
                self.next_read = Instant::now() + Duration::from_secs(2);
                self.error(
                    "电脑未能完成操作，请在终端确认当前状态。",
                    "The computer could not complete the action. Check the terminal.",
                );
            }
        }
    }
    fn receive(&mut self) {
        for _ in 0..32 {
            let Some(worker) = &self.worker else { return };
            let reply = match worker.replies.try_recv() {
                Ok(reply) => reply,
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    if worker.draining() {
                        self.stop_worker();
                        self.data.connection = "offline".into();
                        if !self.secret.is_empty() {
                            self.reconnect_at = Some(Instant::now());
                        }
                        self.changed();
                        return;
                    }
                    self.failed("offline");
                    return;
                }
            };
            match reply {
                Reply::Verification(proof) => {
                    self.data.verification = proof;
                    self.changed();
                }
                Reply::Error(reason) => {
                    self.failed(&reason);
                    return;
                }
                opened @ Reply::Open { .. } => self.opened(opened),
                Reply::Deferred(task) => {
                    if matches!(task, Task::Refresh) {
                        self.refresh_pending = false;
                        self.next_list = Instant::now();
                    } else {
                        self.read_pending = false;
                        self.next_read = Instant::now();
                    }
                }
                Reply::Data(task, result) => {
                    if matches!(task, Task::Refresh) {
                        self.refresh_pending = false;
                    } else if task.background() {
                        self.read_pending = false;
                    } else if !matches!(task, Task::Write(_)) {
                        self.mutation_pending = false;
                    }
                    match result {
                        Ok(reply) => self.accept(task, reply),
                        Err(e) => {
                            if let Task::Send(ticket) = task {
                                let rejected = matches!(
                                    e.split(':').next(),
                                    Some("editor" | "draft" | "blocked" | "missing" | "invalid")
                                );
                                self.finish_send(
                                    ticket,
                                    if rejected {
                                        Outcome::Rejected
                                    } else {
                                        Outcome::Unknown
                                    },
                                );
                            }
                            if let Task::Close(id) = &task
                                && e.starts_with("confirm:")
                            {
                                self.warn_close(
                                    id,
                                    ClosePrompt {
                                        task: true,
                                        input: CloseInput::Empty,
                                    },
                                );
                                continue;
                            }
                            if matches!(task, Task::Read(_) | Task::Poll(_) | Task::Detach)
                                && e.starts_with("missing")
                            {
                                self.attached.clear();
                                self.next_list = Instant::now();
                                continue;
                            }
                            if matches!(
                                task,
                                Task::Attach(..)
                                    | Task::Poll(_)
                                    | Task::Write(_)
                                    | Task::Resize(..)
                            ) {
                                self.attached.clear();
                            }
                            self.failed(&e);
                        }
                    }
                }
            }
        }
    }
    fn tick(&mut self) {
        if self.renewal.is_none()
            && self.relay_expired()
            && matches!(
                self.data.connection.as_str(),
                "connected" | "connecting" | "offline"
            )
        {
            self.failed("expired");
            return;
        }
        let now = Instant::now();
        if self.suspended || self.worker.as_ref().is_some_and(Worker::draining) {
            return;
        }
        if self.reconnect_at.is_some_and(|t| now >= t) && !self.secret.is_empty() {
            self.start(Start::Restore(self.secret.clone()));
            return;
        }
        if self.data.connection != "connected" {
            return;
        }
        // A single ordered stream can have one outstanding request. Don't
        // put another snapshot ahead of an edit that might arrive next.
        if self.refresh_pending
            || self.read_pending
            || self.mutation_pending
            || self.worker.as_ref().is_some_and(Worker::writing)
        {
            return;
        }
        if now >= self.next_list && now >= self.input_until {
            self.refresh_pending = self.queue(Task::Refresh, Request::List);
            // A rejected snapshot must also back off instead of hot-looping.
            // Successful replies set the normal deadline from completion.
            self.next_list = now + Duration::from_millis(3500);
            return;
        }
        let id = self.data.active.clone();
        if !self.attached.is_empty() && !self.can_write() {
            self.read_pending = self.queue(Task::Detach, Request::Detach);
            return;
        }
        if now < self.next_read {
            return;
        }
        let Some(pane) = self.panes.get(&id).cloned() else {
            return;
        };
        let Some(p) = self.sessions.iter().find(|s| s.id == id && s.online) else {
            return;
        };
        if self.data.terminal {
            // Core expands detached shells. Very narrow PTYs can lose wrapped
            // output during reflow. Use an ordinary shell width and let the
            // native text view wrap it. Full-screen programs need exact cells.
            let running = p.status == "running";
            let (mut cols, rows) = self.desired;
            if p.kind == "terminal" && !self.terminal.alternate() {
                cols = cols.max(96);
            }
            self.read_pending = if self.attached != id {
                self.queue(
                    Task::Attach(id, cols, rows),
                    Request::Attach { pane, cols, rows },
                )
            } else if self.terminal.size != (cols, rows) {
                self.queue(
                    Task::Resize(id, cols, rows),
                    Request::Resize { pane, cols, rows },
                )
            } else if now >= self.input_until
                && self.screen_at.is_some_and(|deadline| now >= deadline)
            {
                // A different attached client can resize the PTY. Reconcile
                // the ANSI grid against Core once the resize/output settles.
                self.screen_at = None;
                let lines = if p.kind == "terminal" { 256 } else { 0 };
                self.queue(Task::Screen(id), Request::Read { pane, lines })
            } else {
                self.queue(Task::Poll(id), Request::Poll { pane })
            };
            let delay = match self.idle_polls {
                0..=2 => 85,
                _ if running => 240,
                3..=7 => 240,
                8..=15 => 550,
                _ => 1000,
            };
            self.next_read = now + Duration::from_millis(delay);
        } else {
            self.next_read = now
                + Duration::from_millis(if p.status == "running" {
                    250
                } else if self.data.entries.is_empty() {
                    850
                } else {
                    1800
                });
            let request = Request::Conversation {
                pane,
                include_draft: self
                    .local
                    .panes
                    .get(&id)
                    .is_some_and(|p| p.mirror.pending && p.recipient.is_empty()),
                incremental: !self.data.entries.is_empty(),
            };
            self.read_pending = self.queue(Task::Read(id), request);
        }
    }

    fn select(&mut self, id: String) {
        if self.data.active != id {
            self.data.active = id.clone();
            self.local.active = id.clone();
            self.data.screen.clear();
            self.data.entries.clear();
            self.data.choices = Default::default();
            self.data.cursor = -1;
            self.data.runs.clear();
            self.idle_polls = 0;
            self.next_read = Instant::now();
        }
        let row = self.sessions.iter_mut().find(|p| p.id == id);
        let standalone = row.as_ref().is_some_and(|p| p.kind == "terminal");
        let host = row.as_ref().map_or("", |p| p.host.as_str());
        self.data.agents = self
            .data
            .hosts
            .iter()
            .find(|h| h.name == host)
            .map(|h| h.agents.clone())
            .unwrap_or_default();
        if let Some(p) = row {
            p.unread = false;
        }
        self.data.terminal = standalone;
        if let Some(meta) = self.local.panes.get_mut(&id) {
            meta.unread = false;
            self.data.terminal |= meta.terminal;
        }
    }
    fn reconcile(&mut self, mut panes: Vec<Pane>, hosts: Vec<stoat_link::Host>) {
        // Match the desktop's duplicate numbering, regardless of split order.
        panes.sort_unstable_by(|a, b| {
            (a.id.created_ms, &a.id.address).cmp(&(b.id.created_ms, &b.id.address))
        });
        let mut rows = Vec::new();
        let mut live = HashMap::new();
        let mut dirty = false;
        if panes
            .iter()
            .any(|p| p.previous.is_some() && !self.local.panes.contains_key(&key(p)))
        {
            let saved = self.local.panes.iter().filter_map(|(key, meta)| {
                let (base, agent) = key.rsplit_once(':')?;
                let (address, time) = base.rsplit_once(':')?;
                Some((
                    Identity {
                        id: PaneId {
                            address: address.into(),
                            created_ms: time.parse().ok()?,
                        },
                        agent,
                        launch: meta.launch_id.as_deref(),
                    },
                    key.clone(),
                ))
            });
            let incoming = panes.iter().map(|p| {
                (
                    Identity {
                        id: p.id.clone(),
                        agent: p.agent.as_deref().unwrap_or("terminal"),
                        launch: p.launch_id.as_deref(),
                    },
                    p.previous.clone(),
                    p.origin.clone(),
                )
            });
            let mut moves = continuity::replacements(saved, incoming);
            for p in &panes {
                if let Some(old) = moves.remove(&p.id)
                    && let Some(mut meta) = self.local.panes.remove(&old)
                {
                    let id = key(p);
                    meta.mirror = Default::default();
                    self.local.panes.insert(id.clone(), meta);
                    if self.local.active == old {
                        self.local.active = id.clone();
                    }
                    for other in self.local.panes.values_mut() {
                        if other.recipient == old {
                            other.recipient = id.clone();
                        }
                    }
                    for delivery in &mut self.local.deliveries {
                        if delivery.target == old {
                            delivery.target = id.clone();
                        }
                    }
                    dirty = true;
                }
            }
        }
        for p in panes {
            let id = key(&p);
            let name = host(&p.id).to_owned();
            let kind = p.agent.unwrap_or_else(|| "terminal".into());
            let state = status(&p.status);
            let meta = self.local.panes.entry(id.clone()).or_default();
            if meta.launch_id != p.launch_id {
                meta.launch_id = p.launch_id;
                dirty = true;
            }
            if state != meta.status {
                if state != "idle" {
                    meta.unread = matches!(state, "done" | "error") && id != self.local.active;
                }
                meta.status = state.to_owned();
                dirty = true;
            }
            let online = name.is_empty() || hosts.iter().any(|h| h.name == name && h.online);
            let title = if !p.title.trim().is_empty() {
                p.title
            } else {
                kind.clone()
            };
            rows.push(Session {
                id: id.clone(),
                title,
                cwd: p.cwd,
                host: name,
                kind,
                status: state.into(),
                online,
                unread: meta.unread,
            });
            live.insert(id, p.id);
        }
        // Keep disconnected hosts visible, but never make stale sessions actionable.
        for old in &self.sessions {
            if !live.contains_key(&old.id)
                && hosts.iter().any(|h| h.name == old.host && !h.online)
                && let Some(identity) = self.panes.get(&old.id)
            {
                let mut offline = old.clone();
                offline.online = false;
                rows.push(offline);
                live.insert(old.id.clone(), identity.clone());
            }
        }
        let old_count = self.local.panes.len();
        let present = live
            .keys()
            .filter_map(|id| id.rsplit_once(':').map(|(base, _)| base))
            .collect::<std::collections::HashSet<_>>();
        // A replacement may not be ready on the first refresh after a
        // switch. Preserve the previous identity for referenced local panes.
        let referenced: std::collections::HashSet<_> = self
            .local
            .panes
            .values()
            .filter(|p| !p.recipient.is_empty() && !p.draft.is_empty())
            .map(|p| p.recipient.clone())
            .chain(self.local.deliveries.iter().map(|d| d.target.clone()))
            .collect();
        self.local.panes.retain(|id, meta| {
            // Remote host removal still erases its entries.
            (!id.contains('/') && (!meta.draft.is_empty() || referenced.contains(id)))
                || id
                    .rsplit_once(':')
                    .is_some_and(|(base, _)| present.contains(base))
                || hosts.iter().any(|h| {
                    !h.online && !h.name.is_empty() && id.starts_with(&format!("{}/", h.name))
                })
        });
        dirty |= self.local.panes.len() != old_count;
        let changed = rows != self.sessions || hosts != self.data.hosts;
        let previous = self.panes.get(&self.local.active).cloned();
        self.sessions = rows;
        self.panes = live;
        self.refresh_recoveries();
        self.data.hosts = hosts;
        let chosen = if self.panes.contains_key(&self.local.active) {
            self.local.active.clone()
        } else if let Some(id) = previous
            && let Some((new_key, _)) = self.panes.iter().find(|(_, v)| **v == id)
        {
            new_key.clone()
        } else if self.local.active.is_empty() && !self.local.prefs.restore {
            String::new()
        } else {
            self.sessions
                .first()
                .map_or_else(String::new, |p| p.id.clone())
        };
        dirty |= chosen != self.local.active;
        self.select(chosen);
        if dirty {
            self.save()
        } else if changed {
            self.changed();
        }
    }

    fn accept(&mut self, task: Task, response: Response) {
        match (task, response) {
            (
                Task::Refresh,
                Response::Sessions {
                    panes,
                    hosts,
                    close_guard,
                },
            ) => {
                // A welcome alone is not a usable connection if Core is down.
                self.failures = 0;
                self.close_guard = close_guard;
                self.reconcile(panes, hosts);
                // Measure from completion: a slow List must not continually
                // requeue itself ahead of the first frame or an attach.
                let active = self
                    .sessions
                    .iter()
                    .any(|s| s.online && s.status == "running");
                let delay = if active {
                    1500
                } else if self.data.terminal && self.idle_polls >= 16 {
                    6000
                } else {
                    3500
                };
                self.next_list = Instant::now() + Duration::from_millis(delay);
            }
            (Task::Close(id), Response::ConfirmClose(prompt)) => self.warn_close(&id, prompt),
            (
                Task::Read(id),
                Response::Conversation {
                    entries,
                    choices,
                    native_draft,
                    waiting,
                },
            ) if id == self.data.active && !self.data.terminal => {
                if let Some(p) = self.local.panes.get_mut(&id)
                    && p.mirror.pending
                    && p.submitted.is_none()
                    && p.recipient.is_empty()
                    && let Some(text) = native_draft
                {
                    let changed = p.mirror.capture(&mut p.draft, text);
                    p.mirror.pending = false;
                    if changed {
                        self.save();
                    }
                }
                if self.data.choices != choices {
                    self.data.choices = choices;
                    self.changed();
                }
                if waiting
                    && let Some(row) = self.sessions.iter_mut().find(|s| s.id == id)
                    && row.status != "waiting"
                {
                    row.status = "waiting".into();
                    self.changed();
                }
                if let Some(items) = entries {
                    let history: Vec<_> = items.into_iter().map(as_entry).collect();
                    if self.data.entries != history {
                        self.data.entries = history;
                        self.changed();
                    }
                }
            }
            (Task::Attach(id, cols, rows), Response::Ok) => {
                self.attached = id;
                self.idle_polls = 0;
                self.terminal = Terminal::new(cols, rows);
                self.screen_at = Some(Instant::now() + Duration::from_millis(180));
                self.next_read = Instant::now();
            }
            (Task::Resize(id, cols, rows), Response::Ok) if id == self.attached => {
                self.terminal.resize(cols, rows);
                self.screen_at = Some(Instant::now() + Duration::from_millis(180));
                self.next_read = Instant::now();
            }
            (Task::Screen(id), Response::Content { text, .. })
                if id == self.data.active && self.data.terminal && self.attached == id =>
            {
                if terminal::Frame::correct(&mut self.data, text) {
                    self.changed();
                }
            }
            (Task::Detach, Response::Ok) => {
                self.attached.clear();
                self.next_read = Instant::now();
            }
            (Task::Write(id), Response::Output { bytes })
                if id == self.attached && id == self.data.active && self.data.terminal =>
            {
                self.idle_polls = 0;
                self.input_until = Instant::now() + Duration::from_millis(480);
                // Avoid queuing a redundant Poll behind a successful first-frame
                // echo. A silent input still needs an immediate read.
                self.next_read =
                    Instant::now() + Duration::from_millis(if bytes.is_empty() { 0 } else { 85 });
                if !bytes.is_empty() && self.terminal.update(&bytes).apply(&mut self.data) {
                    self.screen_at = Some(Instant::now() + Duration::from_millis(220));
                    self.changed();
                }
            }
            (Task::Poll(id), Response::Output { bytes })
                if id == self.data.active && self.data.terminal =>
            {
                if bytes.is_empty() {
                    self.idle_polls = self.idle_polls.saturating_add(1);
                } else {
                    self.idle_polls = 0;
                    self.next_read = Instant::now() + Duration::from_millis(65);
                    if self.terminal.update(&bytes).apply(&mut self.data) {
                        self.screen_at = Some(Instant::now() + Duration::from_millis(220));
                        self.changed();
                    }
                }
            }
            (Task::Send(ticket), Response::Ok) => self.finish_send(ticket, Outcome::Accepted),
            (Task::Send(ticket), _) => self.finish_send(ticket, Outcome::Unknown),
            (Task::Launch(terminal), Response::Created { pane }) => {
                let id = key(&pane);
                self.local.active = id.clone();
                let meta = self.local.panes.entry(id).or_default();
                meta.terminal = terminal;
                meta.launch_id = pane.launch_id;
                self.query.clear();
                self.next_list = Instant::now();
                self.save();
            }
            (Task::Write(id), Response::Ok) if id == self.data.active => {
                self.idle_polls = 0;
                self.next_read = Instant::now()
            }
            (Task::Close(id), Response::Ok) => {
                // The user explicitly confirmed discarding this pane's draft.
                self.local.panes.remove(&id);
                self.save();
                self.next_list = Instant::now();
                self.next_read = Instant::now();
            }
            (Task::Configure | Task::Rename | Task::Interrupt, Response::Ok) => {
                self.next_list = Instant::now();
                self.next_read = Instant::now();
            }
            _ => {}
        }
    }
}

impl Mobile {
    fn warn_close(&mut self, id: &str, prompt: ClosePrompt) {
        if id == self.data.active && self.panes.contains_key(id) {
            self.data.confirm_close = id.to_owned();
            self.data.close_prompt = Some(prompt);
            self.next_list = Instant::now();
            self.changed();
        }
    }

    fn command(&mut self, cmd: Command) {
        use Command::*;
        let id = self.data.active.clone();
        match cmd {
            Poll => (),
            NetworkChange => self.network_change(),
            ReviewDraft { id, discard } => self.review_draft(id, discard),
            SyncForeground { active, suspend } => {
                self.sync_foreground(active);
                if !active && !self.store.flush_edits(&self.local) {
                    self.error("未能保存本机偏好。", "Could not save local preferences.");
                }
                if active {
                    self.suspended = false;
                } else if suspend {
                    self.suspended = true;
                    self.receive();
                    // An in-flight pair still belongs to the approval dialog.
                    // Do not revoke it merely because a camera or picker hid us.
                    if self.renewal.is_some() {
                        self.cancel_renewal();
                    } else if self.data.connection == "connecting" {
                        // No input can be queued before welcome. Drop to cancel
                        // this dial now, rather than waiting for its timeout.
                        self.stop_worker();
                        self.reconnect_at = (!self.secret.is_empty()).then(Instant::now);
                        self.data.connection = "offline".into();
                        self.changed();
                    } else if self.data.connection == "connected"
                        && let Some(worker) = &mut self.worker
                    {
                        worker.drain();
                        self.data.connection = "offline".into();
                        self.changed();
                    }
                }
            }
            SyncCloud { epoch, request } => self.cloud_command(epoch, request),
            SyncSettings { action, value } => self.sync_command(&action, Zeroizing::new(value)),
            Locale { language } => {
                self.chinese = language.to_lowercase().starts_with("zh");
            }
            ImportRelay { config } => {
                let config = Zeroizing::new(config);
                if self.worker.is_some() || !self.secret.is_empty() {
                    self.error("请先解除现有配对。", "Remove the current pairing first.");
                    return;
                }
                match stoat_link::check_relay_config(&config) {
                    Ok(url) => {
                        self.data.relay_url = url;
                        self.relay_config = Some(config);
                        self.data.error.clear();
                        self.changed();
                    }
                    Err(e) if e.contains("expired") => {
                        self.error("中继配置已过期。", "The relay configuration has expired.")
                    }
                    Err(_) => self.error(
                        "请检查中继 HTTPS 地址、令牌和 CA 证书。",
                        "Invalid relay configuration.",
                    ),
                }
            }
            RenewRelay { config } => self.renew_relay(Zeroizing::new(config)),
            RelaySaved { id, success } => self.relay_saved(id, success),
            ClearRelay => {
                if self.worker.is_some() || !self.secret.is_empty() {
                    self.error("请先解除现有配对。", "Remove the current pairing first.");
                } else {
                    self.data.relay_url.clear();
                    self.relay_config = None;
                    self.data.error.clear();
                    self.changed();
                }
            }
            ConfirmRelay => {
                if self.data.connection != "relay_confirmation" {
                    return;
                }
                let config = if self.data.relay_target.is_empty() {
                    None
                } else if self.data.relay_target != self.data.relay_url
                    || self.relay_config.is_none()
                {
                    self.error(
                        "中继地址与配对码不一致，请核对设置。",
                        "Check that the relay address matches the pairing code.",
                    );
                    return;
                } else {
                    self.relay_config.clone()
                };
                if let Some(code) = self.pending_relay.take() {
                    self.start(Start::Pair {
                        code,
                        name: self.name.clone(),
                        config,
                    });
                }
            }
            Pair { code } => {
                if self.worker.is_some() || !self.secret.is_empty() {
                    self.error("请先解除现有配对。", "Remove the current pairing first.");
                } else {
                    let code = Zeroizing::new(code);
                    self.pending_relay = None;
                    self.data.relay_target.clear();
                    self.data.connection = "unpaired".into();
                    if code.len() > 4096 {
                        self.error("无法识别配对码。", "Invalid pairing code.");
                        return;
                    }
                    match stoat_link::Client::uses_relay(&code) {
                        Ok(true) => {
                            let Ok(target) = stoat_link::relay_host(&code) else {
                                self.error("配对码中的中继地址无效。", "Invalid relay address.");
                                return;
                            };
                            self.data.relay_target = target.unwrap_or_default();
                            self.pending_relay = Some(code);
                            self.data.connection = "relay_confirmation".into();
                            self.data.error.clear();
                            self.changed();
                        }
                        Ok(false) => {
                            self.start(Start::Pair {
                                code,
                                name: self.name.clone(),
                                config: None,
                            });
                        }
                        Err(_) => self.error("无法识别配对码。", "Invalid pairing code."),
                    }
                }
            }
            Restore { secret } => {
                if self.worker.is_some() || secret.is_empty() {
                    return;
                }
                if !self.secret.is_empty() && *self.secret != secret {
                    self.error("请先解除现有配对。", "Remove the current pairing first.");
                    return;
                }
                self.secret = Zeroizing::new(secret);
                match stoat_link::Client::private_relay(&self.secret) {
                    Ok(Some((url, expiry))) => {
                        self.data.relay_url = url;
                        self.relay_expiry = expiry;
                        if self.relay_expired() {
                            self.failed("expired");
                            return;
                        }
                    }
                    Ok(None) => {
                        self.data.relay_url.clear();
                        self.relay_expiry = None;
                    }
                    Err(_) => {
                        self.stop_worker();
                        self.data.connection = "unavailable".into();
                        self.changed();
                        return;
                    }
                }
                self.start(Start::Restore(self.secret.clone()));
            }
            Reconnect => {
                if !self.secret.is_empty() && self.worker.is_none() && !self.suspended {
                    if self.relay_expired() {
                        self.failed("expired");
                    } else {
                        self.start(Start::Restore(self.secret.clone()));
                    }
                }
            }
            Disconnect => {
                // Consume a queued acknowledgement before dropping its receiver.
                if self.renewal.is_some() {
                    self.cancel_renewal();
                    return;
                }
                let was_pairing = matches!(
                    self.data.connection.as_str(),
                    "pairing" | "relay_confirmation"
                );
                self.receive();
                if was_pairing {
                    self.unpair(false);
                    return;
                }
                if matches!(
                    self.data.connection.as_str(),
                    "revoked" | "relay_expired" | "unavailable"
                ) {
                    return;
                }
                self.stop_worker();
                self.data.connection = if self.secret.is_empty() {
                    "unpaired"
                } else {
                    "offline"
                }
                .into();
                self.changed();
            }
            Forget => self.unpair(false),
            ClearError => {
                self.data.error.clear();
                self.changed();
            }
            Search { text } => {
                self.query = text.chars().take(256).collect();
                self.changed();
            }
            Select { id } => {
                if self.panes.contains_key(&id) {
                    self.query.clear();
                    self.select(id);
                    self.save();
                }
            }
            Draft { text } => {
                if text.len() > MAX_MESSAGE {
                    self.error("草稿过长。", "Draft too long.");
                    return;
                }
                if let Some(p) = self.local.panes.get_mut(&id)
                    && p.draft != text
                {
                    p.mirror.pending = false;
                    p.submitted = None;
                    p.draft = text;
                    self.store.draft(&self.local);
                    self.changed();
                }
            }
            Recipient { id: recipient } => {
                if !recipient.is_empty()
                    && (recipient == id
                        || !self
                            .sessions
                            .iter()
                            .any(|s| s.id == recipient && s.online && s.kind != "terminal"))
                {
                    self.error("请指定一个在线智能体。", "Choose an online agent.");
                    return;
                }
                if let Some(p) = self.local.panes.get_mut(&id) {
                    if p.submitted.is_some() {
                        self.error(
                            "请等待当前消息发送完成。",
                            "Wait for the current message to finish sending.",
                        );
                        return;
                    }
                    p.mirror.pending = false;
                    p.recipient = recipient;
                    self.save();
                }
            }
            Resize { cols, rows } => {
                self.idle_polls = 0;
                self.desired = (cols.clamp(12, 240), rows.clamp(4, 120));
                self.next_read = Instant::now();
            }
            Prefs { mut prefs } => {
                if !matches!(prefs.theme.as_str(), "auto" | "dark" | "light")
                    || !matches!(prefs.language.as_str(), "auto" | "zh" | "en")
                {
                    self.error("外观或语言选项无效。", "Invalid theme or language.");
                    return;
                }
                if !matches!(prefs.cursor.as_str(), "block" | "bar" | "underline") {
                    prefs.cursor = "block".into();
                }
                if ![1.25, 1.5, 1.75].contains(&prefs.line_height) {
                    prefs.line_height = 1.5;
                }
                let chat = stoat_link::preferences::Preferences::CHAT_SIZES;
                let terminal = stoat_link::preferences::Preferences::TERMINAL_SIZES;
                prefs.chat_size = prefs.chat_size.clamp(*chat.start(), *chat.end());
                prefs.terminal_size = prefs
                    .terminal_size
                    .clamp(*terminal.start(), *terminal.end());
                prefs.default_agents.retain(|host, agent| {
                    self.data
                        .hosts
                        .iter()
                        .any(|h| h.name == *host && h.online && h.agents.contains(agent))
                        || self.local.prefs.default_agents.get(host) == Some(agent)
                });
                self.local.prefs = prefs;
                self.save();
            }
            Configure { model, effort } => {
                if !self.data.terminal
                    && self.data.choices.allows(&model, &effort)
                    && let Some(pane) = self.panes.get(&id).cloned()
                {
                    self.queue(
                        Task::Configure,
                        Request::Configure {
                            pane,
                            model,
                            effort,
                        },
                    );
                }
            }
            ToggleView | Approve { .. } => {
                if let Some(p) = self.local.panes.get_mut(&id) {
                    let shell = self
                        .sessions
                        .iter()
                        .any(|s| s.id == id && s.kind == "terminal");
                    p.terminal = shell || matches!(cmd, Approve { .. }) || !p.terminal;
                    p.mirror.pending = !p.terminal && p.recipient.is_empty();
                    self.data.terminal = p.terminal;
                    self.data.screen.clear();
                    self.data.runs.clear();
                    self.data.cursor = -1;
                    self.next_read = Instant::now();
                    self.save();
                }
            }
            Open {
                kind,
                cwd,
                host: chosen,
                terminal,
            } => {
                let host =
                    chosen.unwrap_or_else(|| self.panes.get(&id).map_or("", host).to_owned());
                if self.data.connection != "connected"
                    || !matches!(kind.as_str(), "codex" | "claude" | "pi" | "terminal")
                    || (!host.is_empty()
                        && !self.data.hosts.iter().any(|h| h.name == host && h.online))
                {
                    self.error(
                        "请先连接电脑并选择可用主机。",
                        "Connect and select an available host.",
                    );
                    return;
                }
                let cwd = if cwd.trim().is_empty() {
                    self.sessions
                        .iter()
                        .find(|p| p.id == id && p.host == host)
                        .map(|p| p.cwd.clone())
                } else {
                    Some(cwd)
                };
                self.queue(
                    Task::Launch(terminal.unwrap_or(self.local.prefs.start_terminal)),
                    Request::Launch {
                        host: (!host.is_empty()).then_some(host),
                        agent: (kind != "terminal").then_some(kind),
                        cwd,
                    },
                );
            }
            Split { kind, axis } => {
                if !matches!(axis.as_str(), "right" | "down")
                    || !matches!(kind.as_str(), "codex" | "claude" | "pi" | "terminal")
                {
                    self.error(
                        "请选择有效的分屏方向和打开方式。",
                        "Choose a valid split direction and session type.",
                    );
                    return;
                }
                let Some(pane) = self.panes.get(&id).cloned() else {
                    self.error("请选择原窗格。", "Select a pane to split.");
                    return;
                };
                let Some(source) = self
                    .sessions
                    .iter()
                    .find(|s| s.id == id && s.online && self.data.connection == "connected")
                else {
                    self.error("原窗格已离线。", "The source pane is offline.");
                    return;
                };
                let cli = if source.kind == kind {
                    self.data.terminal
                } else {
                    self.local.prefs.start_terminal
                };
                self.queue(
                    Task::Launch(cli),
                    Request::Split {
                        pane,
                        axis,
                        agent: (kind != "terminal").then_some(kind),
                    },
                );
            }
            Send { text } => self.send_chat(id, text),
            OpenDelivery { ticket } => self.review_action(ticket, false),
            DismissDelivery { ticket } => self.review_action(ticket, true),
            Write { text } => {
                if !self.can_write() {
                    self.error("终端尚未连接。", "Terminal is not connected yet.");
                    return;
                }
                if text.len() > MAX_MESSAGE {
                    self.error(
                        "输入过长，请分段发送。",
                        "Input too long. Send smaller sections.",
                    );
                    return;
                }
                if text.is_empty() {
                    return;
                }
                if let Some(pane) = self.panes.get(&id).cloned() {
                    self.input_until = Instant::now() + Duration::from_millis(480);
                    self.next_read = Instant::now();
                    self.idle_polls = 0;
                    self.queue(
                        Task::Write(id),
                        Request::WriteEcho {
                            pane,
                            bytes: text.into_bytes(),
                        },
                    );
                }
            }
            Rename { title } => {
                let title = title.trim().to_owned();
                if title.is_empty()
                    || title.chars().count() > 80
                    || title.chars().any(char::is_control)
                {
                    self.error("请输入有效的名称。", "Enter a valid name.");
                    return;
                }
                if let Some(pane) = self.panes.get(&id).cloned() {
                    self.queue(Task::Rename, Request::Rename { pane, title });
                }
            }
            Interrupt => {
                if let Some(pane) = self.panes.get(&id).cloned() {
                    self.queue(Task::Interrupt, Request::Interrupt { pane });
                }
            }
            Close { confirmed } => {
                let Some(session) = self.sessions.iter().find(|p| p.id == id) else {
                    return;
                };
                let task = matches!(session.status.as_str(), "running" | "waiting");
                let input = if self
                    .local
                    .panes
                    .get(&id)
                    .is_some_and(|p| !p.draft.trim().is_empty())
                {
                    CloseInput::Draft
                } else if session.kind != "terminal"
                    && (!self.close_guard || self.worker.as_ref().is_some_and(Worker::writing))
                {
                    // An old desktop cannot inspect input. A queued write
                    // may not yet appear in even a current desktop snapshot.
                    CloseInput::Unknown
                } else {
                    CloseInput::Empty
                };
                if !confirmed && (input != CloseInput::Empty || (task && self.local.prefs.confirm))
                {
                    self.warn_close(&id, ClosePrompt { task, input });
                    return;
                }
                if let Some(pane) = self.panes.get(&id).cloned() {
                    self.queue(
                        Task::Close(id),
                        Request::Close {
                            pane,
                            confirmed,
                            confirm_task: Some(self.local.prefs.confirm),
                        },
                    );
                }
            }
        }
    }
}

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
mod tests;

#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod latency;
