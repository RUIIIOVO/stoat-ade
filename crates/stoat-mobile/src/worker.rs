//! Each connection has one ordered request stream. When the phone disconnects,
//! drop queued commands rather than replaying them after a later authorization.
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    thread,
};
use stoat_link::{Client, Request, Response};
use zeroize::Zeroizing;

pub enum Start {
    Pair {
        code: Zeroizing<String>,
        name: String,
        config: Option<Zeroizing<String>>,
    },
    Restore(Zeroizing<String>),
}

pub enum Task {
    Refresh,
    Read(String),
    Screen(String),
    Attach(String, u16, u16),
    Poll(String),
    Resize(String, u16, u16),
    Write(String),
    Detach,
    Send(u64),
    Launch(bool),
    Configure,
    Rename,
    Interrupt,
    Close(String),
}
impl Task {
    pub fn background(&self) -> bool {
        matches!(
            self,
            Self::Refresh
                | Self::Read(_)
                | Self::Screen(_)
                | Self::Attach(..)
                | Self::Poll(_)
                | Self::Resize(..)
                | Self::Detach
        )
    }
}
pub enum Reply {
    Verification(String),
    Open {
        computer: String,
        relay_url: String,
        scope: String,
        monitor: stoat_link::LinkMonitor,
        secret: Zeroizing<String>,
    },
    Error(String),
    Data(Task, Result<Response, String>),
    Deferred(Task),
}

type Work = (Task, Request);
fn write_len(request: &Request) -> usize {
    match request {
        Request::WriteEcho { bytes, .. } => bytes.len(),
        _ => 0,
    }
}

// While a previous write waits for its acknowledgement, coalesce the next
// contiguous keystrokes. Never cross a redraw, a resize or a pane boundary.
fn next_work(tasks: &Receiver<Work>, pending: &mut Option<Work>, slow_link: bool) -> Option<Work> {
    let mut work = pending.take().or_else(|| tasks.recv().ok())?;
    if let (Task::Write(id), Request::WriteEcho { pane, bytes }) = &mut work {
        let mut batch = false;
        let mut grace = slow_link;
        while bytes.len() < super::MAX_MESSAGE {
            let next = match tasks.try_recv() {
                Err(mpsc::TryRecvError::Empty)
                    if batch && grace && !bytes.iter().any(|b| b.is_ascii_control()) =>
                {
                    // Only already queued printable input on high-RTT links
                    // gets a brief opportunity to include a following Return.
                    grace = false;
                    tasks
                        .recv_timeout(std::time::Duration::from_millis(40))
                        .ok()
                }
                result => result.ok(),
            };
            match next {
                Some((
                    Task::Write(next),
                    Request::WriteEcho {
                        pane: other,
                        bytes: more,
                    },
                )) if next == *id
                    && other == *pane
                    && bytes.len() + more.len() <= super::MAX_MESSAGE =>
                {
                    batch = true;
                    bytes.extend_from_slice(&more);
                }
                Some(other) => {
                    *pending = Some(other);
                    break;
                }
                None => break,
            }
        }
    }
    Some(work)
}

#[cfg(test)]
pub(super) struct Sample {
    pub op: &'static str,
    pub start: std::time::Instant,
    pub end: std::time::Instant,
    pub enter: bool,
    pub echoed: bool,
}
pub struct Worker {
    #[cfg(test)]
    pub(super) samples: Arc<std::sync::Mutex<Vec<Sample>>>,
    #[cfg(test)]
    pub(super) marker: Arc<AtomicUsize>,
    work: Option<SyncSender<Work>>,
    queued_bytes: Arc<AtomicUsize>,
    pub replies: Receiver<Reply>,
    cancelled: Arc<AtomicBool>,
    revoke: Arc<AtomicBool>,
}
impl Worker {
    // Tests drive the same queues as the real worker, choosing exactly when a reply arrives.
    #[cfg(test)]
    pub(super) fn test_channels() -> (Self, SyncSender<Reply>, Receiver<Work>) {
        let (work, tasks) = mpsc::sync_channel(64);
        let (events, replies) = mpsc::sync_channel(32);
        (
            Self {
                samples: Default::default(),
                marker: Default::default(),
                work: Some(work),
                queued_bytes: Default::default(),
                replies,
                cancelled: Default::default(),
                revoke: Default::default(),
            },
            events,
            tasks,
        )
    }

    pub fn new(start: Start, #[cfg(test)] one_way: std::time::Duration) -> Self {
        #[cfg(test)]
        let samples = Arc::new(std::sync::Mutex::new(Vec::new()));
        #[cfg(test)]
        let trace = samples.clone();
        #[cfg(test)]
        let marker = Arc::new(AtomicUsize::new(0));
        #[cfg(test)]
        let current = marker.clone();
        let (work, tasks) = mpsc::sync_channel::<Work>(64);
        let (events, replies) = mpsc::sync_channel(32);
        let queued_bytes = Arc::new(AtomicUsize::new(0));
        let outstanding = queued_bytes.clone();
        let cancelled = Arc::new(AtomicBool::new(false));
        let revoke = Arc::new(AtomicBool::new(false));
        let cancel = cancelled.clone();
        let forget = revoke.clone();
        thread::spawn(move || {
            let pair = matches!(start, Start::Pair { .. });
            let result = match start {
                Start::Pair { code, name, config } => Client::pair_cancellable(
                    &code,
                    &name,
                    config.as_ref().map(|c| c.as_str()),
                    cancel.clone(),
                    |proof| {
                        let _ = events.send(Reply::Verification(proof));
                    },
                ),
                Start::Restore(secret) => Client::restore_cancellable(&secret, || {
                    cancel.load(Ordering::Acquire) && !forget.load(Ordering::Acquire)
                }),
            };
            let client = match result {
                Ok(c) => c,
                Err(reason) => {
                    let _ = events.send(Reply::Error(reason));
                    return;
                }
            };
            let opened = events
                .send(Reply::Open {
                    computer: client.computer(),
                    relay_url: client.relay_url().unwrap_or_default(),
                    scope: client.pairing_scope(),
                    monitor: client.monitor(),
                    secret: Zeroizing::new(client.credentials()),
                })
                .is_ok();
            if opened {
                let mut pending = None;
                let mut slow_link = false;
                while let Some((tag, request)) = next_work(&tasks, &mut pending, slow_link) {
                    if cancel.load(Ordering::Acquire) {
                        break;
                    }
                    // A queued background read may yield to typing. Keep user
                    // commands and attachment boundaries strictly in order.
                    if outstanding.load(Ordering::Acquire) > 0
                        && matches!(tag, Task::Poll(_) | Task::Screen(_) | Task::Refresh)
                    {
                        if events.send(Reply::Deferred(tag)).is_err() {
                            break;
                        }
                        continue;
                    }
                    let size = write_len(&request);
                    let began = std::time::Instant::now();
                    #[cfg(test)]
                    let (op, enter, start) = (
                        match &tag {
                            Task::Write(_) => "WriteEcho",
                            Task::Poll(_) => "Poll",
                            Task::Screen(_) => "Screen",
                            Task::Refresh => "List",
                            _ => "other",
                        },
                        matches!(&request,Request::WriteEcho{bytes,..} if bytes.contains(&13)),
                        std::time::Instant::now(),
                    );
                    #[cfg(test)]
                    if !one_way.is_zero() {
                        thread::sleep(one_way);
                        if cancel.load(Ordering::Acquire) {
                            break;
                        }
                    }
                    let result = client.request(request);
                    #[cfg(test)]
                    if !one_way.is_zero() {
                        thread::sleep(one_way);
                    }
                    #[cfg(test)]
                    {
                        let check = format!("terminal-{}", current.load(Ordering::Acquire));
                        let echoed = matches!(&result,Ok(Response::Output{bytes}) if bytes.windows(check.len()).any(|s|s==check.as_bytes()));
                        trace.lock().unwrap().push(Sample {
                            op,
                            start,
                            end: std::time::Instant::now(),
                            enter,
                            echoed,
                        });
                    }
                    if size > 0 {
                        slow_link = began.elapsed() >= std::time::Duration::from_millis(150);
                        outstanding.fetch_sub(size, Ordering::AcqRel);
                    }
                    let ended = result.as_ref().is_err_and(|e| {
                        e.starts_with("expired")
                            || e.starts_with("revoked")
                            || e.starts_with("offline")
                    });
                    if events.send(Reply::Data(tag, result)).is_err() || ended {
                        break;
                    }
                }
            }
            if forget.load(Ordering::Acquire) || (pair && !opened) {
                let _ = client.request(Request::Disconnect);
            }
        });
        Self {
            #[cfg(test)]
            samples,
            #[cfg(test)]
            marker,
            work: Some(work),
            queued_bytes,
            replies,
            cancelled,
            revoke,
        }
    }
    pub fn queue(&self, task: Task, request: Request) -> bool {
        let size = write_len(&request);
        if size > 0 {
            self.queued_bytes.fetch_add(size, Ordering::AcqRel);
        }
        if self
            .work
            .as_ref()
            .is_some_and(|work| work.try_send((task, request)).is_ok())
        {
            true
        } else {
            if size > 0 {
                self.queued_bytes.fetch_sub(size, Ordering::AcqRel);
            }
            false
        }
    }
    /// Backgrounding is different from cancelling. Flush the ordered
    /// commands the user has already submitted and retire this connection.
    /// A new foreground connection must wait for this sender to finish.
    pub fn drain(&mut self) {
        self.work.take();
    }
    pub fn draining(&self) -> bool {
        self.work.is_none()
    }
    pub fn writing(&self) -> bool {
        self.queued_bytes.load(Ordering::Acquire) > 0
    }

    /// Drop the command sender and cancel queued work now, retaining only
    /// the receiver for the one send that might already be in flight.
    pub fn retire(mut self) -> Receiver<Reply> {
        std::mem::replace(&mut self.replies, mpsc::channel().1)
    }

    pub fn revoke(&self) {
        self.revoke.store(true, Ordering::Release);
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use stoat_link::PaneId;
    fn write(id: &str, bytes: &[u8]) -> Work {
        let pane = PaneId {
            address: id.into(),
            created_ms: 42,
        };
        (
            Task::Write(id.into()),
            Request::WriteEcho {
                pane,
                bytes: bytes.to_vec(),
            },
        )
    }
    #[test]
    fn combines_only_consecutive_input_for_the_same_pane() {
        let (tx, rx) = mpsc::sync_channel(64);
        for byte in "printf '输入'\r".as_bytes() {
            tx.send(write("a", &[*byte])).unwrap();
        }
        tx.send((Task::Refresh, Request::List)).unwrap();
        tx.send(write("a", b"abc")).unwrap();
        tx.send(write("b", b"def")).unwrap();
        drop(tx);
        let mut pending = None;
        let (_, Request::WriteEcho { bytes, .. }) = next_work(&rx, &mut pending, false).unwrap()
        else {
            panic!()
        };
        assert_eq!(bytes, "printf '输入'\r".as_bytes());
        assert!(matches!(
            next_work(&rx, &mut pending, false),
            Some((Task::Refresh, Request::List))
        ));
        assert!(matches!(next_work(&rx,&mut pending,false),Some((Task::Write(id),_)) if id=="a"));
        assert!(matches!(next_work(&rx,&mut pending,false),Some((Task::Write(id),_)) if id=="b"));
        assert!(next_work(&rx, &mut pending, false).is_none());
    }
}
