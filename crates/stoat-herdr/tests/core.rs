//! Explicit opt-in. Uses a new isolated Core session and a private config/state root.
#![cfg(unix)]
use std::time::{Duration, Instant};
use stoat_herdr::{Attachment, Client};

fn receive_until(attachment: &Attachment, marker: &str) {
    let deadline = Instant::now() + Duration::from_secs(8);
    let mut bytes = Vec::new();
    loop {
        match attachment
            .output
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        {
            Ok(mut chunk) => bytes.append(&mut chunk),
            Err(e) => panic!("No {marker}: {e}: {}", String::from_utf8_lossy(&bytes)),
        }
        if String::from_utf8_lossy(&bytes).contains(marker) {
            return;
        }
    }
}

#[test]
#[ignore = "requires herdr-core and a disposable config/state root"]
fn live_terminal() -> Result<(), String> {
    let session = std::env::var("STOAT_HERDR_SESSION").unwrap();
    assert!(session.starts_with("sqa-"));
    for key in ["XDG_CONFIG_HOME", "XDG_STATE_HOME"] {
        assert!(std::env::var(key).unwrap().contains(&session));
    }
    let client = Client::connect()?;
    let _ = client.agents(None)?;
    let updates = client.subscribe()?;
    assert!(client.list()?.terminals.is_empty());
    let t = client.run(None, Some("/tmp"), None, 80, 24)?;
    updates.recv_timeout(Duration::from_secs(3)).unwrap();
    let (wake, notified) = std::sync::mpsc::sync_channel(1);
    let a = client.attach_with_waker(
        &t.address,
        80,
        24,
        std::sync::Arc::new(move || {
            let _ = wake.try_send(());
        }),
    )?;
    a.focus(true)?;
    a.resize(97, 31)?;
    a.write(b"printf 'raw-%d\\n' 3001; stty size\r")?;
    notified.recv_timeout(Duration::from_secs(5)).unwrap();
    receive_until(&a, "31 97");
    assert!(client.read(&t.address, 0)?.contains("raw-3001"));
    client.label(&t.address, "check", "ready")?;
    drop(a);
    drop(client);
    let second = Client::connect()?;
    let snapshot = second.list()?;
    assert_eq!(snapshot.terminals.len(), 1);
    assert_eq!(snapshot.terminals[0].address, t.address);
    assert_eq!(snapshot.terminals[0].labels["check"], "ready");
    let resumed = second.attach(&t.address, 97, 31)?;
    receive_until(&resumed, "raw-3001");
    second.send(&t.address, "printf 'sent-%d\\n' 3002")?;
    receive_until(&resumed, "sent-3002");
    resumed.write(b"sleep 30\r")?;
    let deadline = Instant::now() + Duration::from_secs(5);
    while !second.list()?.terminals[0]
        .foreground
        .as_ref()
        .is_some_and(|f| f.name.contains("sleep"))
    {
        assert!(Instant::now() < deadline, "sleep never reached foreground");
        std::thread::sleep(Duration::from_millis(100));
    }
    second.interrupt(&t.address)?;
    // The prompt is shell- and user-specific. Wait for the interrupted
    // process to leave the foreground before checking a second command.
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let current = second
            .list()?
            .terminals
            .into_iter()
            .find(|item| item.address == t.address)
            .ok_or("Shell exited during interrupt")?;
        if !current
            .foreground
            .is_some_and(|fg| fg.name.contains("sleep"))
        {
            break;
        }
        assert!(Instant::now() < deadline, "sleep remained in foreground");
        std::thread::sleep(Duration::from_millis(100));
    }
    resumed.write(b"printf 'stopped-%d\\n' 3003\r")?;
    receive_until(&resumed, "stopped-3003");
    second.kill(&t.address)?;
    assert!(second.list()?.terminals.is_empty());
    Ok(())
}
