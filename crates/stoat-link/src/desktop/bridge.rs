use super::*;
use crate::{CloseInput, ClosePrompt, Host, Pane, PaneId, Request, Response};
use stoat_herdr::{Attachment, Client, CloseIntent, CloseWarning, Snapshot, Terminal};
use tokio::{sync::Semaphore, time::timeout};

pub(super) async fn listen(shared: Arc<Shared>, ep: Endpoint, generation: u64) {
    let slots = Arc::new(Semaphore::new(24));
    while let Some(incoming) = ep.accept().await {
        let Ok(slot) = slots.clone().try_acquire_owned() else {
            incoming.refuse();
            continue;
        };
        let shared = shared.clone();
        tokio::spawn(async move {
            let _slot = slot;
            if let Ok(Ok(conn)) = timeout(Duration::from_secs(8), async { incoming.await }).await {
                session(shared, conn, generation).await;
            }
        });
    }
}

async fn session(shared: Arc<Shared>, conn: Connection, generation: u64) {
    let peer = conn.remote_id().to_string();
    let core = Arc::new(Mutex::new(None));
    let mut session = Some(Session::new((shared.history)()));
    let mut authenticated = false;
    loop {
        let deadline = if authenticated { 90 } else { 10 };
        let Ok(Ok((mut tx, mut rx))) =
            timeout(Duration::from_secs(deadline), conn.accept_bi()).await
        else {
            break;
        };
        let limit = if authenticated { MAX_REQUEST } else { 1024 };
        let Ok(Ok(bytes)) = timeout(Duration::from_secs(8), rx.read_to_end(limit)).await else {
            break;
        };
        let Ok(msg) = serde_json::from_slice::<Message>(&bytes) else {
            break;
        };
        let mut finish = false;
        let reply = if !authenticated {
            match authenticate(&shared, &peer, generation, &conn, msg).await {
                Err(error) => {
                    finish = true;
                    Err(error)
                }
                Ok(()) => {
                    {
                        let mut state = shared.state.lock().unwrap();
                        if !state.authorized(&peer) || state.generation != generation {
                            break;
                        }
                        let link = Link {
                            connection: conn.clone(),
                            core: core.clone(),
                        };
                        if let Some(old) = state.connections.insert(peer.clone(), link) {
                            old.disconnect();
                        }
                    }
                    authenticated = true;
                    let watch = conn.clone();
                    let notify = shared.notify.clone();
                    tokio::spawn(async move {
                        use futures_lite::StreamExt;
                        let mut paths = watch.paths_stream();
                        while paths.next().await.is_some() {
                            notify();
                        }
                    });
                    (shared.notify)();
                    let computer = hostname::get()
                        .ok()
                        .and_then(|n| n.into_string().ok())
                        .unwrap_or_else(|| "Stoat".into());
                    Ok(Answer::Welcome { computer })
                }
            }
        } else if let Message::Action(request) = msg {
            if !shared.state.lock().unwrap().can_request(&peer, &conn) {
                break;
            }
            if matches!(request, Request::Disconnect) {
                finish = true;
                let shared = shared.clone();
                let id = peer.clone();
                let current = conn.clone();
                tokio::task::spawn_blocking(move || {
                    let mut state = shared.state.lock().unwrap();
                    if state.generation != generation || !state.can_request(&id, &current) {
                        return Err("revoked".into());
                    }
                    state.remove(&id, false)
                })
                .await
                .unwrap_or_else(|_| Err("offline: credential store unavailable".into()))
                .map(|()| Answer::Data(Response::Ok))
            } else {
                let state = shared.clone();
                let id = peer.clone();
                let connection = conn.clone();
                let core = core.clone();
                let mut worker = session.take().unwrap();
                let work = tokio::task::spawn_blocking(move || {
                    let reply = worker.execute(request, core, &state, &id, &connection);
                    (worker, reply)
                });
                let result = tokio::select! {_ = conn.closed()=>break, result=work=>result};
                let Ok((worker, reply)) = result else { break };
                if !shared.state.lock().unwrap().can_request(&peer, &conn) {
                    break;
                }
                session = Some(worker);
                reply.map(Answer::Data)
            }
        } else {
            break;
        };
        let Ok(mut out) = serde_json::to_vec(&reply) else {
            break;
        };
        if out.len() > MAX_RESPONSE {
            out = br#"{"Err":"invalid: response too large"}"#.to_vec();
        }
        if !matches!(
            timeout(Duration::from_secs(12), tx.write_all(&out)).await,
            Ok(Ok(()))
        ) || tx.finish().is_err()
        {
            break;
        }
        if finish {
            let _ = timeout(Duration::from_secs(2), tx.stopped()).await;
            break;
        }
    }
    if authenticated {
        let mut state = shared.state.lock().unwrap();
        if state.can_request(&peer, &conn) {
            state.connections.remove(&peer);
            if let Some(device) = state
                .vault
                .as_mut()
                .and_then(|v| v.devices.iter_mut().find(|d| d.id == peer))
            {
                device.last_seen = now();
            }
        }
        drop(state);
        if let Some(client) = core.lock().unwrap().take() {
            client.disconnect();
        }
        (shared.notify)();
    }
    conn.close(0u32.into(), b"closed");
}

async fn authenticate(
    shared: &Arc<Shared>,
    id: &str,
    generation: u64,
    conn: &Connection,
    msg: Message,
) -> Result<(), String> {
    let (decision, expires) = {
        let mut state = shared.state.lock().unwrap();
        if !state.active() || state.generation != generation {
            return Err("offline".into());
        }
        let (token, name) = match msg {
            Message::Resume => {
                return if state.authorized(id) {
                    Ok(())
                } else {
                    Err("revoked".into())
                };
            }
            Message::Pair { nonce, name } => (nonce, name),
            Message::Action(_) => return Err("denied".into()),
        };
        if name.trim().is_empty() || name.len() > 64 || name.contains(char::is_control) {
            return Err("invalid: device name".into());
        }
        let invite = state.invite.as_ref().ok_or("expired")?;
        if invite.expires <= Instant::now()
            || !bool::from(token.as_bytes().ct_eq(invite.nonce.as_bytes()))
        {
            return Err("expired".into());
        }
        if state.authorized(id) || state.unsaved.contains_key(id) {
            return Err("denied: device already paired".into());
        }
        let expires = invite.expires;
        state.invite = None;
        let (reply, decision) = oneshot::channel();
        state.pending = Some(Pending {
            device: Device {
                id: id.to_string(),
                name,
                online: false,
                link: Default::default(),
                last_seen: now(),
            },
            expires,
            reply,
        });
        (decision, expires)
    };
    (shared.notify)();
    let result = tokio::select! {
        _=conn.closed()=>Err("offline".into()),
        approval=timeout(expires.saturating_duration_since(Instant::now()),decision)=>match approval {
            Ok(Ok(true))=>Ok(()),
            Ok(_)=>Err("denied".into()),
            Err(_)=>Err("expired".into()),
        }
    };
    let mut state = shared.state.lock().unwrap();
    if state
        .pending
        .as_ref()
        .is_some_and(|p| p.device.id == id && p.expires == expires)
    {
        state.pending = None;
    }
    drop(state);
    (shared.notify)();
    result
}

fn pane(t: &Terminal) -> Pane {
    let title = t
        .labels
        .get("title")
        .filter(|v| !v.trim().is_empty())
        .cloned()
        .or_else(|| {
            t.status
                .as_ref()
                .map(|s| s.title.clone())
                .filter(|s| !s.is_empty())
        })
        .or_else(|| (!t.title.is_empty()).then(|| t.title.clone()))
        .unwrap_or_else(|| match t.agent.as_deref() {
            Some("codex") => "Codex".into(),
            Some("claude") => "Claude Code".into(),
            Some("pi") => "Pi".into(),
            _ => t
                .cwd
                .rsplit(['/', '\\'])
                .find(|s| !s.is_empty())
                .unwrap_or(&t.cwd)
                .to_owned(),
        });
    Pane {
        launch_id: t.launch_id().map(str::to_owned),
        origin: t.origin().map(|(address, created_ms)| PaneId {
            address,
            created_ms,
        }),
        previous: t.previous().map(|(address, created_ms)| PaneId {
            address,
            created_ms,
        }),
        id: PaneId {
            address: t.address.clone(),
            created_ms: t.created_ms,
        },
        cwd: t
            .foreground
            .as_ref()
            .map(|fg| &fg.cwd)
            .filter(|cwd| !cwd.is_empty())
            .unwrap_or(&t.cwd)
            .clone(),
        title,
        agent: t.agent.clone(),
        status: t
            .status
            .as_ref()
            .map(|s| s.state.clone())
            .unwrap_or_else(|| {
                if t.agent.is_none() && t.foreground.is_some() && !t.is_shell() {
                    "working".into()
                } else {
                    "idle".into()
                }
            }),
    }
}

fn validate_size(cols: u16, rows: u16) -> Result<(), String> {
    if !(2..=512).contains(&cols) || !(2..=256).contains(&rows) {
        Err("invalid: terminal size".into())
    } else {
        Ok(())
    }
}
fn target(snapshot: &Snapshot, id: &PaneId) -> Result<Terminal, String> {
    snapshot
        .terminals
        .iter()
        .find(|t| t.address == id.address && t.created_ms == id.created_ms)
        .cloned()
        .ok_or_else(|| "missing: terminal changed or closed".into())
}

struct Attached {
    pane: PaneId,
    target: Option<String>,
    channel: Attachment,
    pending: std::collections::VecDeque<u8>,
}

impl Attached {
    fn output(&mut self, after_write: bool, submitted: bool) -> Result<Response, String> {
        const LIMIT: usize = 96 * 1024;
        let deadline = Instant::now() + Duration::from_millis(25);
        if after_write && self.pending.is_empty() {
            // A successful write is final. Timeouts or closure after it cannot
            // signal a failed submission; a later poll reports disconnection.
            if let Ok(bytes) = self.channel.output.recv_timeout(Duration::from_millis(18)) {
                self.pending.extend(bytes);
            }
        }
        while self.pending.len() < LIMIT {
            match self.channel.output.try_recv() {
                Ok(data) => self.pending.extend(data),
                Err(std::sync::mpsc::TryRecvError::Disconnected)
                    if !after_write && self.pending.is_empty() =>
                {
                    return Err("detached: terminal stream closed".into());
                }
                Err(std::sync::mpsc::TryRecvError::Empty)
                    if submitted && !self.pending.is_empty() =>
                {
                    // The first packet often contains just the echoed carriage
                    // return. Coalesce prompt and output without another RTT.
                    let wait = deadline
                        .saturating_duration_since(Instant::now())
                        .min(Duration::from_millis(8));
                    if wait.is_zero() {
                        break;
                    }
                    match self.channel.output.recv_timeout(wait) {
                        Ok(data) => self.pending.extend(data),
                        Err(_) => break,
                    }
                }
                Err(_) => break,
            }
        }
        let count = self.pending.len().min(LIMIT);
        Ok(Response::Output {
            bytes: self.pending.drain(..count).collect(),
        })
    }
}

struct Session {
    history: History,
    attachment: Option<Attached>,
    agents: HashMap<String, (Instant, Vec<String>)>,
}
impl Session {
    fn new(history: History) -> Self {
        Self {
            history,
            attachment: None,
            agents: HashMap::new(),
        }
    }
    fn channel(&self, id: &PaneId) -> Result<&Attachment, String> {
        self.attachment
            .as_ref()
            .filter(|stream| &stream.pane == id)
            .map(|stream| &stream.channel)
            .ok_or_else(|| "detached: open the terminal again".into())
    }
    fn host(&mut self, client: &Client, name: &str, online: bool) -> Host {
        if online
            && self
                .agents
                .get(name)
                .is_none_or(|(at, _)| at.elapsed() > Duration::from_secs(30))
        {
            let list = client
                .agents((!name.is_empty()).then_some(name))
                .unwrap_or_default();
            self.agents.insert(name.into(), (Instant::now(), list));
        }
        Host {
            name: name.into(),
            label: String::new(),
            default_agent: None,
            online,
            agents: self
                .agents
                .get(name)
                .map(|v| v.1.clone())
                .unwrap_or_default(),
        }
    }
    fn execute(
        &mut self,
        req: Request,
        core: Arc<Mutex<Option<Client>>>,
        state: &Shared,
        id: &str,
        connection: &Connection,
    ) -> Result<Response, String> {
        let known = core.lock().unwrap().clone();
        let client = if let Some(c) = known {
            c
        } else {
            let c = Client::connect().map_err(|_| "offline: Herdr Core unavailable")?;
            let guard = state.state.lock().unwrap();
            if !guard.can_request(id, connection) {
                return Err("revoked".into());
            }
            *core.lock().unwrap() = Some(c.clone());
            c
        };
        // Raw terminal bytes are scoped to the currently attached Core channel,
        // never re-resolved by a possibly recycled terminal address.
        if let Request::Poll { pane }
        | Request::Write { pane, .. }
        | Request::WriteEcho { pane, .. }
        | Request::Resize { pane, .. } = &req
            && let Some((name, _)) = pane.address.split_once('/')
            && !self.attachment.as_ref().is_some_and(|stream| {
                stream.target.as_ref().is_some_and(|expected| {
                    state.remotes.lock().unwrap().get(name).map(|r| &r.target) == Some(expected)
                })
            })
        {
            self.attachment = None;
            return Err("detached: machine removed".into());
        }
        match &req {
            Request::Poll { pane: id }
            | Request::Write { pane: id, .. }
            | Request::WriteEcho { pane: id, .. } => {
                let stream = self
                    .attachment
                    .as_mut()
                    .filter(|stream| stream.pane == *id)
                    .ok_or_else(|| "detached: open the terminal again".to_owned())?;
                if let Request::Write { bytes, .. } | Request::WriteEcho { bytes, .. } = &req {
                    if bytes.len() > 128 * 1024 {
                        return Err("invalid: input too large".into());
                    }
                    stream.channel.write(bytes)?;
                    if matches!(&req, Request::Write { .. }) {
                        return Ok(Response::Ok);
                    }
                }
                let submitted = matches!(&req,Request::WriteEcho{bytes,..} if bytes.contains(&13)||bytes.contains(&10));
                let output = stream.output(matches!(&req, Request::WriteEcho { .. }), submitted);
                if output.is_err() {
                    self.attachment = None;
                }
                return output;
            }
            Request::Resize {
                pane: id,
                cols,
                rows,
            } => {
                validate_size(*cols, *rows)?;
                self.channel(id)?.resize(*cols, *rows)?;
                return Ok(Response::Ok);
            }
            Request::Detach => {
                self.attachment = None;
                return Ok(Response::Ok);
            }
            _ => {}
        }
        let mut snapshot = client.list().map_err(|_| {
            core.lock().unwrap().take();
            self.attachment = None;
            "offline: Herdr Core disconnected"
        })?;
        if !state.state.lock().unwrap().can_request(id, connection) {
            return Err("revoked".into());
        }
        {
            let remotes = state.remotes.lock().unwrap();
            snapshot.machines.retain(|m| {
                remotes.get(&m.name).is_some_and(|target| {
                    m.target.strip_prefix("ssh://").unwrap_or(&m.target) == target.target
                })
            });
            snapshot.terminals.retain(|t| {
                t.address.split_once('/').is_none_or(|(host, _)| {
                    snapshot
                        .machines
                        .iter()
                        .any(|m| m.name == host && m.state == "connected")
                })
            });
        }
        let incremental = matches!(req, Request::ReadUpdates { .. });
        match req {
            Request::List => {
                let mut hosts = state
                    .remotes
                    .lock()
                    .unwrap()
                    .values()
                    .map(|r| {
                        let mut host = r.metadata.clone();
                        host.online = host.name.is_empty()
                            || snapshot
                                .machines
                                .iter()
                                .any(|m| m.name == host.name && m.state == "connected");
                        host
                    })
                    .collect::<Vec<_>>();
                if !hosts.iter().any(|h| h.name.is_empty()) {
                    hosts.push(self.host(&client, "", true));
                }
                hosts.sort_by(|a, b| a.name.cmp(&b.name));
                let panes = snapshot.terminals.iter().map(pane).collect();
                return Ok(Response::Sessions {
                    panes,
                    hosts,
                    close_guard: true,
                });
            }
            Request::Read { pane: id, lines } | Request::ReadUpdates { pane: id, lines } => {
                let t = target(&snapshot, &id)?;
                // Reading history from a full-screen CLI can synthesize scroll
                // events. Read just its viewport and use the agent's native log.
                let history = if t.agent.is_some() {
                    0
                } else {
                    lines.min(500) as usize
                };
                let text = client.read(&id.address, history)?;
                return match if lines == 0 {
                    Some(Vec::new())
                } else {
                    (self.history)(&t, incremental)
                } {
                    Some(entries) => Ok(Response::Content { text, entries }),
                    None => Ok(Response::Screen { text }),
                };
            }
            Request::Conversation {
                pane: id,
                include_draft,
                incremental,
            } => {
                let t = target(&snapshot, &id)?;
                let screen = client.read(&id.address, 0)?;
                let waiting = stoat_herdr::interactive_prompt(&screen);
                let native_draft = if include_draft {
                    t.editor(&screen).and_then(|editor| editor.draft)
                } else {
                    None
                };
                return Ok(Response::Conversation {
                    entries: (self.history)(&t, incremental),
                    choices: models::choices_from(&client, &t, &screen),
                    native_draft,
                    waiting,
                });
            }
            Request::Configure {
                pane,
                model,
                effort,
            } => {
                let t = target(&snapshot, &pane)?;
                // Once the old process stops, promotion or recovery must survive
                // closing the phone connection. Use a desktop-owned transport.
                let switch = Client::connect().map_err(|_| "offline: Herdr Core unavailable")?;
                if !state.state.lock().unwrap().can_request(id, connection) {
                    return Err("revoked".into());
                }
                models::configure(&switch, &t, &model, &effort)
                    .map_err(|e| format!("configure: {e}"))?;
            }
            Request::Send {
                pane: id,
                expected_agent,
                expected_editor,
                text,
            } => {
                let t = target(&snapshot, &id)?;
                if t.agent.as_deref() != Some(expected_agent.as_str()) {
                    return Err("missing: selected agent changed".into());
                }
                if text.trim().is_empty()
                    || text.len() > 128 * 1024
                    || text
                        .chars()
                        .any(|c| c.is_control() && !matches!(c, '\r' | '\n' | '\t'))
                {
                    return Err("invalid: unsupported message text".into());
                }
                client.send_message(
                    &t,
                    &text,
                    !t.labels.contains_key("stoat-agent"),
                    expected_editor.as_deref(),
                )?;
            }
            Request::Keys { pane: id, keys } => {
                let t = target(&snapshot, &id)?;
                if t.status.as_ref().is_none_or(|s| s.state != "blocked")
                    || keys.len() != 1
                    || !matches!(
                        keys[0].as_str(),
                        "up" | "down" | "left" | "right" | "enter" | "esc" | "tab"
                    )
                {
                    return Err("denied: use native terminal controls".into());
                }
                client.keys(&id.address, &[&keys[0]])?;
            }
            Request::Interrupt { pane: id } => {
                target(&snapshot, &id)?;
                client.interrupt(&id.address)?;
            }
            Request::Launch { host, cwd, agent } => {
                let host = host.as_deref().filter(|s| !s.is_empty());
                if let Some(name) = host
                    && !snapshot
                        .machines
                        .iter()
                        .any(|m| m.name == name && m.state == "connected")
                {
                    return Err("offline: host unavailable".into());
                }
                let t = client.run(host, cwd.as_deref(), agent.as_deref(), 96, 28)?;
                return Ok(Response::Created {
                    pane: Box::new(pane(&t)),
                });
            }
            Request::Split {
                pane: id,
                axis,
                agent,
            } => {
                let source = target(&snapshot, &id)?;
                if source.reason.is_some() {
                    return Err("missing: split source unavailable".into());
                }
                let t = client.split(&source, &axis, agent.as_deref(), 96, 28)?;
                return Ok(Response::Created {
                    pane: Box::new(pane(&t)),
                });
            }
            Request::Rename { pane: id, title } => {
                target(&snapshot, &id)?;
                if title.len() > 256 || title.contains(char::is_control) {
                    return Err("invalid: title".into());
                }
                client.label(&id.address, "title", title.trim())?;
            }
            Request::Close {
                pane,
                confirmed,
                confirm_task,
            } => {
                let terminal = target(&snapshot, &pane)?;
                // Old phones also sent "confirmed" when task warnings were
                // disabled. They cannot explicitly consent to losing input.
                let intent = if confirmed && confirm_task.is_some() {
                    CloseIntent::Confirmed
                } else {
                    CloseIntent::Check {
                        confirm_task: confirm_task.unwrap_or(!confirmed),
                    }
                };
                if let Some(warning) = client.close_terminal(&terminal, intent)? {
                    if confirm_task.is_none() {
                        return Err(match warning {
                            CloseWarning::Task => "confirm: task running",
                            _ => "invalid: check terminal input on the desktop or update the phone",
                        }
                        .into());
                    }
                    let prompt = match warning {
                        CloseWarning::Task => ClosePrompt {
                            task: true,
                            input: CloseInput::Empty,
                        },
                        CloseWarning::Draft { task } => ClosePrompt {
                            task,
                            input: CloseInput::Draft,
                        },
                        CloseWarning::Unreadable { task } => ClosePrompt {
                            task,
                            input: CloseInput::Unknown,
                        },
                    };
                    return Ok(Response::ConfirmClose(prompt));
                }
            }
            Request::Attach {
                pane: id,
                cols,
                rows,
            } => {
                validate_size(cols, rows)?;
                let source = target(&snapshot, &id)?;
                // A failed retry must not prevent manual access to the live PTY.
                let _ = client.retry_stale_resume(&source);
                // Align first paint with the phone's visible history limit.
                let channel = client.attach_with_history(&id.address, cols, rows, 256)?;
                let target = id.address.split_once('/').and_then(|(name, _)| {
                    snapshot.machines.iter().find(|m| m.name == name).map(|m| {
                        m.target
                            .strip_prefix("ssh://")
                            .unwrap_or(&m.target)
                            .to_owned()
                    })
                });
                self.attachment = Some(Attached {
                    pane: id,
                    target,
                    channel,
                    pending: Default::default(),
                });
            }
            _ => return Err("invalid: unknown operation".into()),
        }
        Ok(Response::Ok)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mobile_titles_match_desktop_fallbacks() {
        let mut t = Terminal {
            cwd: r"C:\projects\client\".into(),
            ..Default::default()
        };
        assert_eq!(pane(&t).title, "client");
        for (agent, name) in [("codex", "Codex"), ("claude", "Claude Code"), ("pi", "Pi")] {
            t.agent = Some(agent.to_owned());
            assert_eq!(pane(&t).title, name);
        }
        t.labels.insert("title".into(), "renamed".into());
        assert_eq!(pane(&t).title, "renamed");
    }
}
