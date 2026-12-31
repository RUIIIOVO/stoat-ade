//! The UI never waits on a Herdr RPC. Byte streams are serviced separately so
//! a remote handshake cannot stall typing or repainting other sessions.
use super::Kind;
use crate::transcripts::children::{ChildReader, Watch};
use std::sync::{
    Arc, Weak,
    atomic::{AtomicBool, Ordering},
};
use std::{
    collections::HashMap,
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender, TryRecvError},
    thread,
    time::{Duration, Instant},
};
use stoat_herdr::{Attachment, Client, Permission, Snapshot, Terminal};

pub enum Setting {
    Model(String, String),
    Permission(Permission),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub address: String,
    pub created_ms: u64,
    pub shell: bool,
    pub codex_thread: Option<String>,
    pub remote: Option<(String, String)>,
    pub kind: Kind,
}
impl Target {
    fn live(&self, client: &Client) -> Result<Terminal, String> {
        self.resolve(client.list()?)
    }
    fn resolve(&self, snapshot: Snapshot) -> Result<Terminal, String> {
        if let Some((name, address)) = &self.remote {
            if !self.address.starts_with(&format!("{name}/"))
                || !snapshot.machines.iter().any(|m| {
                    m.name == *name && m.state == "connected" && super::remote_matches(m, address)
                })
            {
                return Err("Remote host is offline or has changed".into());
            }
        } else if self.address.contains('/') {
            return Err("Invalid local terminal address".into());
        }
        snapshot
            .terminals
            .into_iter()
            .find(|t| t.address == self.address && t.created_ms == self.created_ms)
            .ok_or_else(|| "The terminal has closed or changed".to_owned())
    }
    fn confirm_agent(&self, t: &Terminal) -> Result<(), String> {
        if self.kind == Kind::Terminal
            || t.agent.as_deref().and_then(Kind::parse) != Some(self.kind)
        {
            return Err("The agent is no longer running in this terminal".into());
        }
        if t.codex_resume
            .as_ref()
            .is_some_and(|history| self.codex_thread.as_ref() != Some(&history.id))
            || (self.kind == Kind::Codex
                && self.codex_thread.is_some()
                && t.thread.is_some()
                && self.codex_thread != t.thread)
        {
            return Err("Codex switched conversations. Wait for the history tab to open.".into());
        }
        if t.status.as_ref().is_some_and(|s| {
            matches!(
                s.state.as_str(),
                "working" | "blocked" | "waiting" | "running"
            )
        }) {
            return Err("Agent is busy or waiting for approval".into());
        }
        Ok(())
    }
}
#[derive(Debug)]
pub struct Launch {
    pub host: u64,
    pub target: Option<String>,
    pub path: String,
    pub kind: Kind,
    pub selector: u64,
    pub shell: Option<String>,
    pub cli: bool,
    pub history: bool,
}
pub enum Request {
    ClaudeFolder {
        target: Target,
        cwd: String,
        launch_id: String,
        prompt: stoat_herdr::ClaudeFolderPrompt,
        trust: bool,
    },
    Configure(u64, Target, Setting),
    RetryResume(Target),
    PreserveCodex {
        pane: u64,
        target: Target,
        resumed: String,
        previous: Option<String>,
        cwd: String,
    },
    Refresh,
    Visible(Vec<(String, u64)>, Option<Watch>),
    Discover(u64, Option<String>),
    Launch(Launch),
    Send {
        ticket: u64,
        pending: Weak<()>,
        target: Target,
        expected_editor: Option<String>,
        references: Vec<(Target, String)>,
        text: String,
    },
    Interrupt(Target),
    CloseWindow {
        id: u64,
        target: Target,
        confirmed: bool,
    },
    CloseEmpty(u64, Target),
    Remove(u64, Vec<(u64, Target)>),
    Rename(Target, String),
    Attach(u64, Target, u16, u16),
    Connect(u64, String, String),
    Disconnect(String, String),
}
pub enum Input {
    Stop,
    Ready,
    Attach(u64, Attachment, u16, u16),
    Detach(u64),
    ResetAll,
    Write(u64, Vec<u8>),
    Resize(u64, u16, u16),
    Focus(Option<u64>),
}
pub(super) enum Delivered {
    Chat(Option<u64>),
    Command(u64),
}
pub enum Event {
    Choices(String, u64, stoat_link::Choices, Option<Permission>),
    Configured(u64),
    ChildHistory(Watch, Vec<crate::conversation::Entry>),
    Delivery(u64, Result<Delivered, String>),
    Snapshot(Snapshot),
    InterruptedSwitch(Vec<String>),
    Transcript(
        String,
        u64,
        Vec<crate::conversation::Entry>,
        Option<crate::transcripts::Usage>,
    ),
    Agents(u64, super::AgentProbe),
    Created(Launch, Box<Terminal>),
    CodexPreserved {
        pane: u64,
        live: Box<Terminal>,
        original: Box<Terminal>,
    },
    PreserveFailed(u64, String),
    Closed(u64, Target),
    Kept(u64),
    RemovalFinished(u64, Result<(), String>),
    WindowClose(u64, Target, Result<super::close::Outcome, String>),

    LaunchFailed(u64, String),
    InvalidPath(u64, String),
    Failed(String),
    Offline(String),
    ConnectFailed(u64, String),
    Attached(u64, u16, u16),
    Detached(u64),
    Output(u64, Vec<u8>),
}

#[derive(Clone)]
struct Sink {
    tx: SyncSender<Event>,
    ctx: egui::Context,
}
impl Sink {
    fn emit(&self, event: Event) {
        if self.tx.send(event).is_ok() {
            self.ctx.request_repaint()
        }
    }
}

pub struct Backend {
    requests: Sender<Request>,
    input: Sender<Input>,
    pub events: Receiver<Event>,
}
impl Drop for Backend {
    fn drop(&mut self) {
        let _ = self.input.send(Input::Stop);
    }
}
#[derive(Clone)]
struct Wake {
    input: Sender<Input>,
    pending: Arc<AtomicBool>,
}
impl Wake {
    fn notify(&self) {
        if !self.pending.swap(true, Ordering::AcqRel) {
            let _ = self.input.send(Input::Ready);
        }
    }
}
impl Backend {
    pub fn start(ctx: egui::Context) -> Self {
        let (requests, rx) = mpsc::channel();
        let (input, inputs) = mpsc::channel();
        let (tx, events) = mpsc::sync_channel(256);
        let sink = Sink { tx, ctx };
        let pump_sink = sink.clone();
        let wake = Wake {
            input: input.clone(),
            pending: Arc::new(AtomicBool::new(false)),
        };
        let pump_wake = wake.clone();
        thread::spawn(move || stream_pump(inputs, pump_sink, pump_wake));
        let attach = input.clone();
        thread::spawn(move || control(rx, attach, sink, wake));
        Self {
            requests,
            input,
            events,
        }
    }
    pub fn request(&self, r: Request) {
        let _ = self.requests.send(r);
    }
    pub fn input(&self, i: Input) {
        let _ = self.input.send(i);
    }
}

fn stream_pump(rx: Receiver<Input>, sink: Sink, wake: Wake) {
    let mut streams = HashMap::<u64, Attachment>::new();
    let mut focus = None;
    while let Ok(input) = rx.recv() {
        let result = match input {
            Input::Stop => return,
            Input::Ready => {
                wake.pending.store(false, Ordering::Release);
                Ok(())
            }
            Input::ResetAll => {
                streams.clear();
                Ok(())
            }
            Input::Attach(id, channel, cols, rows) => {
                let _ = channel.focus(focus == Some(id));
                streams.insert(id, channel);
                sink.emit(Event::Attached(id, cols, rows));
                Ok(())
            }
            Input::Detach(id) => {
                streams.remove(&id);
                Ok(())
            }
            Input::Write(id, data) => streams
                .get(&id)
                .ok_or_else(|| "Terminal is not attached".to_owned())
                .and_then(|a| a.write(&data)),
            Input::Resize(id, w, h) => streams.get(&id).map_or(Ok(()), |a| a.resize(w, h)),
            Input::Focus(id) => {
                if let Some(old) = focus.and_then(|k| streams.get(&k)) {
                    let _ = old.focus(false);
                }
                focus = id;
                if let Some(current) = id.and_then(|k| streams.get(&k)) {
                    let _ = current.focus(true);
                }
                Ok(())
            }
        };
        if let Err(e) = result {
            sink.emit(Event::Failed(e));
        }
        streams.retain(|id, channel| {
            let mut data = Vec::new();
            let mut closed = false;
            while data.len() < 128 * 1024 {
                match channel.output.try_recv() {
                    Ok(mut buf) => data.append(&mut buf),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        closed = true;
                        break;
                    }
                }
            }
            if data.len() >= 128 * 1024 {
                wake.notify();
            }
            if !data.is_empty() {
                sink.emit(Event::Output(*id, data));
            }
            if closed {
                sink.emit(Event::Detached(*id));
            }
            !closed
        });
    }
}

#[derive(Default)]
struct HistoryBatch {
    snapshot: Snapshot,
    child: Option<Watch>,
    reveal: Vec<(String, u64)>,
}

fn transcripts(rx: Receiver<HistoryBatch>, sink: Sink) {
    let mut watch = None;
    let mut child = ChildReader::default();
    let mut reader = crate::transcripts::Transcripts::default();
    let mut current = Snapshot::default();
    loop {
        // Read large transcripts in bounded batches without waiting half a
        // second between batches. Never spin on a partial last record.
        let wait = if reader.catching_up() || child.catching_up() {
            Duration::ZERO
        } else {
            Duration::from_millis(500)
        };
        match rx.recv_timeout(wait) {
            Ok(batch) => {
                current = batch.snapshot;
                watch = batch.child;
                reader.reveal(&batch.reveal);
                if watch.is_none() {
                    child.reset();
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                if current.terminals.is_empty() {
                    continue;
                }
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
        reader.update(&current, |address, entries, usage| {
            if let Some(t) = current.terminals.iter().find(|t| t.address == address) {
                sink.emit(Event::Transcript(address, t.created_ms, entries, usage));
            }
        });
        if let Some(selected) = &watch
            && let Some(t) = current
                .terminals
                .iter()
                .find(|t| t.address == selected.address && t.created_ms == selected.created)
            && let Some(entries) = child.update(selected, t, &reader)
        {
            sink.emit(Event::ChildHistory(selected.clone(), entries));
        }
    }
}

struct Message {
    client: Client,
    ticket: u64,
    pending: Weak<()>,
    target: Target,
    expected_editor: Option<String>,
    references: Vec<(Target, String)>,
    text: String,
}

fn send_queue(rx: Receiver<Message>, sink: Sink) {
    for message in rx {
        if message.pending.upgrade().is_none() {
            continue;
        }
        let result = message.target.live(&message.client).and_then(|terminal| {
            message.target.confirm_agent(&terminal)?;
            let mut text = message.text;
            if crate::conversation::is_command(message.target.kind, &text) {
                if message.target.shell
                    || !message.references.is_empty()
                    || terminal.launch_id().is_none()
                {
                    return Err("command: not a managed local command".to_owned());
                }
                if message.pending.upgrade().is_none() {
                    return Err("Message cancelled".into());
                }
                message.client.open_command(&terminal, text.trim())?;
                return Ok(Delivered::Command(terminal.created_ms));
            }
            let mut quotes = Vec::new();
            for (source, title) in &message.references {
                let t = source
                    .live(&message.client)
                    .map_err(|_| "reference: closed")?;
                if t.address == terminal.address
                    || t.launch_id().is_none()
                    || t.agent.as_deref() != Some(source.kind.id())
                    || t.thread != source.codex_thread
                {
                    return Err("reference: changed".into());
                }
                quotes.push(crate::transcripts::quote(&t, title).ok_or("reference: unavailable")?);
            }
            crate::transcripts::append_quotes(&mut text, &quotes);
            // Resolving the target may have taken time. Either endpoint's
            // host may have been removed before delivery started.
            if message.pending.upgrade().is_none() {
                return Err("Message cancelled".into());
            }
            // Shell-launched agents can return to an ordinary shell. Ask
            // Core to recheck their reported state at delivery time.
            message.client.send_message(
                &terminal,
                &text,
                message.target.shell,
                message.expected_editor.as_deref(),
            )?;
            Ok(Delivered::Chat(
                message
                    .expected_editor
                    .is_some()
                    .then_some(message.target.created_ms),
            ))
        });
        sink.emit(Event::Delivery(message.ticket, result));
    }
}

fn control(rx: Receiver<Request>, input: Sender<Input>, sink: Sink, wake: Wake) {
    let notifier: Arc<dyn Fn() + Send + Sync> = Arc::new(move || wake.notify());
    let (history_tx, history_rx) = mpsc::channel();
    let (messages, message_rx) = mpsc::channel();
    let history_sink = sink.clone();
    let send_sink = sink.clone();
    thread::spawn(move || transcripts(history_rx, history_sink));
    thread::spawn(move || send_queue(message_rx, send_sink));
    let mut visible = Vec::<(String, u64)>::new();
    let mut newly_visible = Vec::new();
    let mut background = HashMap::new();
    let mut watch: Option<Watch> = None;
    let mut client = None;
    let mut subscription = None::<Receiver<()>>;
    let mut interrupted = Vec::new();
    let mut configured = None;
    let mut refresh = Instant::now();
    let mut last_query = Instant::now();
    let mut next_retry = Duration::from_secs(1);
    loop {
        if subscription.as_ref().is_some_and(|s| s.try_recv().is_ok()) {
            refresh = refresh.min(last_query + Duration::from_millis(150));
        }
        if Instant::now() >= refresh {
            let result = (|| -> Result<Snapshot, String> {
                let reconnected = client.is_none();
                if reconnected {
                    let connected = Client::connect()?;
                    subscription = connected.subscribe().ok();
                    client = Some(connected);
                }
                let (snapshot, unresolved) = client.as_ref().unwrap().workspace(reconnected)?;
                if unresolved != interrupted {
                    interrupted = unresolved;
                    if !interrupted.is_empty() {
                        sink.emit(Event::InterruptedSwitch(interrupted.clone()));
                    }
                }
                Ok(snapshot)
            })();
            last_query = Instant::now();
            match result {
                Ok(snapshot) => {
                    // Finish collecting public child activity even if the user
                    // switches tabs before the parent receives its result.
                    let now = Instant::now();
                    background.retain(|_, until| *until > now);
                    for t in &snapshot.terminals {
                        if t.launch_id().is_some() && t.has_active_task() {
                            background.insert(
                                (t.address.clone(), t.created_ms),
                                now + Duration::from_secs(8),
                            );
                        }
                    }
                    let shown = |t: &Terminal| {
                        visible.iter().any(|(address, created)| {
                            t.address == *address && t.created_ms == *created
                        })
                    };
                    let history = Snapshot {
                        terminals: snapshot
                            .terminals
                            .iter()
                            .filter(|t| {
                                t.agent.is_some()
                                    && t.labels.contains_key("stoat-log")
                                    && !t.address.contains('/')
                                    && (shown(t)
                                        || background
                                            .contains_key(&(t.address.clone(), t.created_ms)))
                            })
                            .cloned()
                            .collect(),
                        machines: vec![],
                    };
                    sink.emit(Event::Snapshot(snapshot));
                    for t in history.terminals.iter().filter(|t| shown(t)) {
                        let client = client.as_ref().unwrap();
                        let screen = client.read(&t.address, 0).unwrap_or_default();
                        let (choices, mode) =
                            stoat_link::desktop::models::session_choices(client, t, &screen);
                        sink.emit(Event::Choices(
                            t.address.clone(),
                            t.created_ms,
                            choices,
                            mode,
                        ));
                    }
                    let _ = history_tx.send(HistoryBatch {
                        snapshot: history,
                        child: watch.clone(),
                        reveal: std::mem::take(&mut newly_visible),
                    });
                    refresh = last_query
                        + Duration::from_secs(if subscription.is_some() { 5 } else { 2 });
                    next_retry = Duration::from_secs(1);
                }
                Err(e) => {
                    client = None;
                    subscription = None;
                    let _ = input.send(Input::ResetAll);
                    let _ = history_tx.send(HistoryBatch::default());
                    sink.emit(Event::Offline(e));
                    refresh = last_query + next_retry;
                    next_retry = (next_retry * 2).min(Duration::from_secs(30));
                }
            }
        }
        // Release the composer only after the new terminal identity has reached
        // the UI. A send between kill and reconciliation targets the old PTY.
        if let Some(id) = configured.take() {
            sink.emit(Event::Configured(id));
        }
        let timeout = refresh
            .saturating_duration_since(Instant::now())
            .min(Duration::from_millis(125));
        let request = match rx.recv_timeout(timeout) {
            Ok(r) => r,
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => continue,
        };
        if let Request::Visible(ids, next) = request {
            watch = next;
            newly_visible = ids
                .iter()
                .filter(|target| !visible.contains(target))
                .cloned()
                .collect();
            visible = ids;
            if client.is_some() {
                refresh = Instant::now();
            }
            continue;
        }
        if matches!(request, Request::Refresh) {
            refresh = Instant::now();
            continue;
        }
        let Some(client) = client.as_ref() else {
            let reason = "Herdr is offline".to_owned();
            match request {
                Request::CloseWindow { id, target, .. } => {
                    sink.emit(Event::WindowClose(id, target, Err(reason)))
                }
                Request::CloseEmpty(id, _) => sink.emit(Event::Kept(id)),
                Request::Remove(id, _) => sink.emit(Event::RemovalFinished(id, Err(reason))),
                Request::Launch(spec) => sink.emit(Event::LaunchFailed(spec.selector, reason)),
                Request::Send { ticket, .. } => sink.emit(Event::Delivery(ticket, Err(reason))),
                Request::Configure(id, ..) => {
                    sink.emit(Event::Configured(id));
                    sink.emit(Event::Failed(reason));
                }
                Request::Discover(host, _) => sink.emit(Event::Agents(host, Err(reason))),
                Request::Attach(id, ..) => sink.emit(Event::Detached(id)),
                Request::PreserveCodex { pane, .. } => {
                    sink.emit(Event::PreserveFailed(pane, reason))
                }
                _ => sink.emit(Event::Failed(reason)),
            }
            continue;
        };
        let mut invalidate = true;
        let result = match request {
            Request::Refresh | Request::Visible(..) => Ok(()),
            Request::PreserveCodex {
                pane,
                target,
                resumed,
                previous,
                cwd,
            } => {
                let result = target.live(client).and_then(|live| {
                    if live.agent.as_deref() != Some("codex")
                        || live
                            .codex_resume
                            .as_ref()
                            .is_none_or(|history| history.id != resumed)
                        || previous.as_ref() == Some(&resumed)
                    {
                        return Err("Codex changed while restoring the conversation".to_owned());
                    }
                    let original = client.reopen_codex(
                        &cwd,
                        previous.as_deref(),
                        (live.cols.max(1), live.rows.max(1)),
                    )?;
                    Ok(Event::CodexPreserved {
                        pane,
                        live: Box::new(live),
                        original: Box::new(original),
                    })
                });
                sink.emit(result.unwrap_or_else(|e| Event::PreserveFailed(pane, e)));
                Ok(())
            }
            Request::RetryResume(target) => target
                .live(client)
                .and_then(|t| client.retry_stale_resume(&t)),
            Request::ClaudeFolder {
                target,
                cwd,
                launch_id,
                prompt,
                trust,
            } => target
                .live(client)
                .and_then(|t| client.answer_claude_folder(&t, &cwd, &launch_id, prompt, trust)),
            Request::Configure(id, target, setting) => {
                let result = target.live(client).and_then(|t| {
                    target.confirm_agent(&t)?;
                    match setting {
                        Setting::Model(model, effort) => {
                            stoat_link::desktop::models::configure(client, &t, &model, &effort)
                        }
                        Setting::Permission(mode) => client.set_permission(&t, mode),
                    }
                });
                configured = Some(id);
                result.map_err(|e| format!("configure: {e}"))
            }
            Request::Discover(host, target) => {
                invalidate = false;
                let result = client.agents(target.as_deref()).map(|list| {
                    list.iter()
                        .filter_map(|s| Kind::parse(s))
                        .filter(|k| *k != Kind::Terminal)
                        .collect()
                });
                sink.emit(Event::Agents(host, result));
                Ok(())
            }
            Request::Launch(spec) => {
                if spec.host == 0 && !std::path::Path::new(&spec.path).is_dir() {
                    sink.emit(Event::InvalidPath(spec.selector, spec.path));
                    continue;
                }
                let agent = (spec.kind != Kind::Terminal).then(|| spec.kind.id());
                let cwd = (!spec.path.is_empty() && spec.path != "~").then_some(spec.path.as_str());
                let result = match spec.shell.as_deref() {
                    None if spec.history && spec.kind == Kind::Codex && spec.host == 0 => {
                        client.codex_history(&spec.path)
                    }
                    Some(shell) if spec.host == 0 && agent.is_none() => {
                        client.run_local_shell(&spec.path, shell, (96, 28))
                    }
                    _ => client.run(spec.target.as_deref(), cwd, agent, 96, 28),
                };
                match result {
                    Ok(t) => sink.emit(Event::Created(spec, Box::new(t))),
                    Err(e) => sink.emit(Event::LaunchFailed(spec.selector, e)),
                }
                Ok(())
            }
            Request::Send {
                ticket,
                pending,
                target,
                expected_editor,
                references,
                text,
            } => {
                if messages
                    .send(Message {
                        client: client.clone(),
                        ticket,
                        pending,
                        target,
                        expected_editor,
                        references,
                        text,
                    })
                    .is_err()
                {
                    sink.emit(Event::Delivery(ticket, Err("Message queue offline".into())));
                }
                Ok(())
            }
            Request::Rename(target, title) => target
                .live(client)
                .and_then(|_| client.label(&target.address, "title", &title)),
            Request::Remove(entry, targets) => {
                let result = targets.into_iter().try_for_each(|(id, target)| {
                    let live = target.live(client)?;
                    if let Some(history) = &live.codex_resume
                        && !target.shell
                        && target.codex_thread.as_ref() != Some(&history.id)
                    {
                        return Err("The conversation changed before removal".to_owned());
                    }
                    if client
                        .close_terminal(&live, stoat_herdr::CloseIntent::Confirmed)?
                        .is_some()
                    {
                        return Err("Terminal closure was not confirmed".into());
                    }
                    sink.emit(Event::Closed(id, target));
                    Ok(())
                });
                sink.emit(Event::RemovalFinished(entry, result));
                Ok(())
            }
            Request::CloseEmpty(id, target) => {
                // Never confirm a warning implicitly. A changed task, a CLI
                // draft or an unreadable editor leaves the closed tab intact.
                let removed = target.live(client).is_ok_and(|live| {
                    target.confirm_agent(&live).is_ok()
                        && super::sync::state_of(&live) == super::Status::Idle
                        && crate::transcripts::unused_launch(&live)
                        && matches!(
                            client.close_terminal(
                                &live,
                                stoat_herdr::CloseIntent::Check { confirm_task: true }
                            ),
                            Ok(None)
                        )
                });
                sink.emit(if removed {
                    Event::Closed(id, target)
                } else {
                    Event::Kept(id)
                });
                Ok(())
            }
            Request::CloseWindow {
                id,
                target,
                confirmed,
            } => {
                use super::close::Outcome;
                // Re-read on both the initial click and confirmation. Never
                // interrupt a replacement terminal or a task that has finished.
                let outcome = target.live(client).and_then(|live| {
                    if live
                        .codex_resume
                        .as_ref()
                        .is_some_and(|h| Some(&h.id) != target.codex_thread.as_ref())
                        || (!target.shell
                            && live.agent.as_deref().and_then(Kind::parse) != Some(target.kind))
                    {
                        return Err("The conversation changed before closing.".into());
                    }
                    let status = super::sync::state_of(&live);
                    if !live.has_active_task()
                        && !matches!(status, super::Status::Running | super::Status::Waiting)
                    {
                        Ok(Outcome::Idle)
                    } else if confirmed {
                        client.interrupt(&live.address)?;
                        Ok(Outcome::Interrupted)
                    } else {
                        Ok(Outcome::Busy {
                            waiting: status == super::Status::Waiting,
                        })
                    }
                });
                sink.emit(Event::WindowClose(id, target, outcome));
                Ok(())
            }
            Request::Interrupt(target) => target
                .live(client)
                .and_then(|_| client.interrupt(&target.address)),
            Request::Attach(id, target, w, h) => {
                invalidate = false;
                match target
                    .live(client)
                    .and_then(|_| client.attach_with_waker(&target.address, w, h, notifier.clone()))
                {
                    Ok(channel) => {
                        let _ = input.send(Input::Attach(id, channel, w, h));
                        Ok(())
                    }
                    Err(e) => {
                        sink.emit(Event::Detached(id));
                        Err(e)
                    }
                }
            }
            Request::Connect(id, name, target) => {
                let result = client.list().and_then(|s| {
                    if let Some(existing) = s.machines.iter().find(|m| m.name == name) {
                        if !super::remote_matches(existing, &target) {
                            return Err("SSH target mismatch".into());
                        }
                        client.reconnect(&name)
                    } else {
                        client
                            .add_machine(&target, Some(&name))
                            .and_then(|machine| {
                                if matches!(machine.state.as_str(), "connected" | "connecting") {
                                    Ok(())
                                } else {
                                    Err(machine.why.unwrap_or(machine.state))
                                }
                            })
                    }
                });
                if let Err(reason) = result {
                    sink.emit(Event::ConnectFailed(id, reason));
                }
                Ok(())
            }
            Request::Disconnect(name, target) => client.list().and_then(|s| {
                if s.machines
                    .iter()
                    .any(|m| m.name == name && super::remote_matches(m, &target))
                {
                    client.remove_machine(&name)
                } else {
                    Ok(())
                }
            }),
        };
        if let Err(reason) = result {
            sink.emit(Event::Failed(reason));
        }
        if invalidate {
            refresh = Instant::now();
        }
    }
}
