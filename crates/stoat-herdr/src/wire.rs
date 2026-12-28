//! Core generation 1: line-delimited hello, then multiplexed little-endian frames.
//! https://github.com/herdrdev/herdr-core/blob/master/schema/README.md
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io::{self, BufRead, BufReader, Read, Write},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, SyncSender, TrySendError},
    },
    time::Duration,
};

const DATA: u8 = 0;
const CREDIT: u8 = 1;
const CLOSE: u8 = 2;
const RESIZE: u8 = 3;
const FOCUS: u8 = 4;
const MAX: usize = 16 * 1024 * 1024;

type Reply = Result<Value, String>;

type Waker = Arc<dyn Fn() + Send + Sync>;
struct Ready(Option<Waker>);
impl Ready {
    fn notify(&self) {
        if let Some(wake) = &self.0 {
            wake();
        }
    }
}
impl Drop for Ready {
    fn drop(&mut self) {
        self.notify();
    }
}
enum Sink {
    // Field order matters: disconnect the receiver before its final wake.
    Terminal(SyncSender<Vec<u8>>, Ready, Arc<()>),
    Invalidate(SyncSender<()>),
}

struct Pending {
    reply: mpsc::Sender<Reply>,
    sink: Option<Sink>,
}

#[derive(Default)]
struct Routes {
    calls: HashMap<u64, Pending>,
    streams: HashMap<u32, Sink>,
    error: Option<String>,
}

pub(crate) struct Transport {
    next: AtomicU64,
    child: Mutex<Child>,
    output: Mutex<ChildStdin>,
    routes: Mutex<Routes>,
}

impl Drop for Transport {
    fn drop(&mut self) {
        // The child is only the stdio bridge, never the Core server or its PTYs.
        let child = self.child.get_mut().unwrap();
        let _ = child.kill();
        let _ = child.wait();
    }
}

fn response(message: &mut Value) -> Reply {
    if let Some(error) = message.get("error") {
        let reason = error["message"].as_str().unwrap_or("Herdr error");
        let hint = error["data"]["hint"].as_str().unwrap_or("");
        return Err(format!("{reason} {hint}").trim().into());
    }
    message
        .get_mut("result")
        .map(Value::take)
        .ok_or_else(|| "Invalid Herdr response".into())
}

fn read_frame(reader: &mut impl Read) -> io::Result<(u32, u8, Vec<u8>)> {
    let mut header = [0; 9];
    reader.read_exact(&mut header)?;
    let channel = u32::from_le_bytes(header[..4].try_into().unwrap());
    let len = u32::from_le_bytes(header[5..].try_into().unwrap()) as usize;
    if len > MAX {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Oversized Herdr frame",
        ));
    }
    let mut payload = vec![0; len];
    reader.read_exact(&mut payload)?;
    Ok((channel, header[4], payload))
}

fn write_frame(out: &mut impl Write, channel: u32, kind: u8, bytes: &[u8]) -> io::Result<()> {
    if bytes.len() > MAX {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Oversized Herdr frame",
        ));
    }
    let mut header = [0; 9];
    header[..4].copy_from_slice(&channel.to_le_bytes());
    header[4] = kind;
    header[5..].copy_from_slice(&(bytes.len() as u32).to_le_bytes());
    out.write_all(&header)?;
    out.write_all(bytes)?;
    out.flush()
}

fn handshake(reader: &mut impl BufRead) -> Result<(), String> {
    let mut line = Vec::new();
    reader
        .take(MAX as u64)
        .read_until(b'\n', &mut line)
        .map_err(|e| e.to_string())?;
    if line.is_empty() {
        return Err("Herdr Core bridge closed before hello".into());
    }
    let hello = response(&mut serde_json::from_slice(&line).map_err(|e| e.to_string())?)?;
    if hello["generation"] != 1 || hello["framed"] != true {
        return Err("Herdr Core requires generation 1 framed mode".into());
    }
    Ok(())
}

fn listen(connection: Weak<Transport>, mut reader: impl Read) -> Result<(), String> {
    loop {
        let (channel, kind, bytes) =
            read_frame(&mut reader).map_err(|e| format!("Herdr disconnected: {e}"))?;
        let Some(conn) = connection.upgrade() else {
            return Ok(());
        };
        match (channel, kind) {
            (0, DATA) => {
                let mut message: Value =
                    serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
                let Some(id) = message["id"].as_u64() else {
                    continue;
                };
                let result = response(&mut message);
                let mut routes = conn.routes.lock().unwrap();
                let Some(call) = routes.calls.remove(&id) else {
                    continue;
                };
                // Install the route before waking the caller so the first paint is never lost.
                if let (Some(sink), Ok(value)) = (call.sink, &result)
                    && let Some(ch) = channel_id(value)
                {
                    routes.streams.insert(ch, sink);
                }
                let _ = call.reply.send(result);
            }
            (0, CLOSE) => return Err("Herdr Core closed the connection".into()),
            (ch, CLOSE) => {
                conn.routes.lock().unwrap().streams.remove(&ch);
            }
            (ch, DATA) => {
                let consumed = bytes.len() as u32;
                let mut routes = conn.routes.lock().unwrap();
                let remains_open = match routes.streams.get(&ch) {
                    Some(Sink::Terminal(sender, ready, _)) => {
                        let sent = sender.try_send(bytes).is_ok();
                        if sent {
                            ready.notify();
                        }
                        sent
                    }
                    Some(Sink::Invalidate(sender)) => {
                        matches!(sender.try_send(()), Ok(()) | Err(TrySendError::Full(())))
                    }
                    None => continue,
                };
                // A slow view must not stall sibling views or the RPC response channel.
                // Close only that stream so the caller can reattach to a fresh paint.
                if !remains_open {
                    routes.streams.remove(&ch);
                }
                drop(routes);
                if remains_open {
                    conn.frame(ch, CREDIT, &consumed.to_le_bytes())?;
                } else {
                    conn.frame(ch, CLOSE, &[])?;
                }
            }
            _ => {}
        }
    }
}

fn channel_id(value: &Value) -> Option<u32> {
    u32::try_from(value["channel"].as_u64()?)
        .ok()
        .filter(|id| *id != 0)
}

impl Transport {
    pub(crate) fn connect(mut command: Command) -> Result<Arc<Self>, String> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Herdr Core: {e}"))?;
        let stdout = child.stdout.take().unwrap();
        let input = child.stdin.take().unwrap();
        let conn = Arc::new(Self {
            child: Mutex::new(child),
            output: Mutex::new(input),
            next: AtomicU64::new(2),
            routes: Mutex::new(Routes::default()),
        });
        let hello = json!({"jsonrpc":"2.0", "id":1, "method":"hello","params":{"generation":1,"framed":true}});
        writeln!(conn.output.lock().unwrap(), "{hello}").map_err(|e| e.to_string())?;
        let (ready_tx, ready_rx) = mpsc::channel();
        let connection = Arc::downgrade(&conn);
        std::thread::Builder::new()
            .name("stoat-herdr".into())
            .spawn(move || {
                let mut reader = BufReader::new(stdout);
                let result = handshake(&mut reader);
                let ok = result.is_ok();
                if ready_tx.send(result).is_err() || !ok {
                    return;
                }
                if let Err(error) = listen(connection.clone(), reader)
                    && let Some(conn) = connection.upgrade()
                {
                    let mut routes = conn.routes.lock().unwrap();
                    routes.error = Some(error.clone());
                    routes.streams.clear();
                    for (_, call) in routes.calls.drain() {
                        let _ = call.reply.send(Err(error.clone()));
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        ready_rx
            .recv_timeout(Duration::from_secs(20))
            .map_err(|_| "Herdr Core handshake timed out")??;
        Ok(conn)
    }

    fn frame(&self, channel: u32, kind: u8, data: &[u8]) -> Result<(), String> {
        write_frame(&mut *self.output.lock().unwrap(), channel, kind, data)
            .map_err(|e| format!("Herdr: {e}"))
    }

    fn request(&self, method: &str, params: Value, sink: Option<Sink>) -> Reply {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let bytes =
            serde_json::to_vec(&json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}))
                .map_err(|e| e.to_string())?;
        let (tx, rx) = mpsc::channel();
        {
            let mut routes = self.routes.lock().unwrap();
            if let Some(error) = &routes.error {
                return Err(error.clone());
            }
            routes.calls.insert(id, Pending { reply: tx, sink });
        }
        let timeout = match method {
            "terminal.send" | "terminal.keys" => 90,
            "machine.add" | "machine.connect" => 60,
            _ => 20,
        };
        if let Err(e) = self.frame(0, DATA, &bytes) {
            self.routes.lock().unwrap().calls.remove(&id);
            return Err(e);
        }
        rx.recv_timeout(Duration::from_secs(timeout))
            .unwrap_or_else(|_| {
                self.routes.lock().unwrap().calls.remove(&id);
                Err(format!(
                    "Herdr {method} timed out. Check the session before retrying."
                ))
            })
    }

    pub(crate) fn disconnect(&self) {
        let _ = self.child.lock().unwrap().kill();
    }
    pub(crate) fn rpc(&self, method: &str, params: Value) -> Reply {
        self.request(method, params, None)
    }

    pub(crate) fn subscribe(&self, labels: Value) -> Result<Receiver<()>, String> {
        let (send, rx) = mpsc::sync_channel(1);
        let reply = self.request(
            "events.subscribe",
            json!({"labels":labels}),
            Some(Sink::Invalidate(send)),
        )?;
        channel_id(&reply).ok_or("Missing Herdr event channel")?;
        Ok(rx)
    }

    pub(crate) fn attach(
        self: &Arc<Self>,
        id: &str,
        cols: u16,
        rows: u16,
        history: u16,
        on_ready: Option<Waker>,
    ) -> Result<Attachment, String> {
        let (send, output) = mpsc::sync_channel(256);
        let lease = Arc::new(());
        let reply = self.request(
            "terminal.attach",
            json!({"terminal":id,"cols":cols,"rows":rows,"history":history}),
            Some(Sink::Terminal(send, Ready(on_ready), lease.clone())),
        )?;
        let channel = channel_id(&reply).ok_or("Missing Herdr terminal channel")?;
        Ok(Attachment {
            output,
            channel,
            lease,
            conn: self.clone(),
        })
    }
}

pub struct Attachment {
    pub output: Receiver<Vec<u8>>,
    channel: u32,
    lease: Arc<()>,
    conn: Arc<Transport>,
}

impl Attachment {
    fn frame(&self, kind: u8, bytes: &[u8]) -> Result<(), String> {
        // Check after acquiring the writer: a slow pipe may have queued us
        // behind CLOSE. A reused channel number belongs to a different view.
        let mut output = self.conn.output.lock().unwrap();
        {
            let mut routes = self.conn.routes.lock().unwrap();
            if !matches!(
                routes.streams.get(&self.channel),
                Some(Sink::Terminal(_, _, owner)) if Arc::ptr_eq(owner, &self.lease)
            ) {
                return Err("detached: terminal stream closed".into());
            }
            if kind == CLOSE {
                routes.streams.remove(&self.channel);
            }
        }
        // Never hold the route table during blocking I/O. Core does not
        // acknowledge raw input; a later close must not trigger a replay.
        write_frame(&mut *output, self.channel, kind, bytes).map_err(|e| format!("Herdr: {e}"))
    }

    pub fn write(&self, data: &[u8]) -> Result<(), String> {
        for chunk in data.chunks(32 * 1024) {
            self.frame(DATA, chunk)?;
        }
        Ok(())
    }

    pub fn resize(&self, cols: u16, rows: u16) -> Result<(), String> {
        if cols == 0 || rows == 0 {
            return Err("Invalid terminal size".into());
        }
        let mut size = [0; 4];
        size[..2].copy_from_slice(&cols.to_le_bytes());
        size[2..].copy_from_slice(&rows.to_le_bytes());
        self.frame(RESIZE, &size)
    }

    pub fn focus(&self, focused: bool) -> Result<(), String> {
        self.frame(FOCUS, &[u8::from(focused)])
    }
}

impl Drop for Attachment {
    fn drop(&mut self) {
        let _ = self.frame(CLOSE, &[]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn framing_handles_embedded_newlines_and_non_text_bytes() {
        let mut bytes = Vec::new();
        write_frame(&mut bytes, 513, DATA, b"\x1b\n\xff").unwrap();
        assert_eq!(bytes, [1, 2, 0, 0, 0, 3, 0, 0, 0, 27, 10, 255]);
        assert_eq!(
            read_frame(&mut &bytes[..]).unwrap(),
            (513, 0, b"\x1b\n\xff".to_vec())
        );
        assert!(read_frame(&mut &[255; 9][..]).is_err());
    }
    #[test]
    fn surfaces_core_hints() {
        let mut error =
            json!({"error":{"message":"not connected","data":{"hint":"check the machine"}}});
        assert_eq!(
            response(&mut error).unwrap_err(),
            "not connected check the machine"
        );
    }
}

#[cfg(all(test, unix))]
mod guard_tests;
