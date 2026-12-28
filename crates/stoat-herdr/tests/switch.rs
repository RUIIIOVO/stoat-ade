//! Opt-in, isolated Herdr integration. Use a disposable HOME, private XDG
//! directories and a fresh sqa-switch-* session. Never runs a real agent.
#![cfg(unix)]
use std::{
    env, fs,
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};
use stoat_herdr::Client;

fn wait(mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !ready() {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for the isolated CLI"
        );
        thread::sleep(Duration::from_millis(30));
    }
}

#[test]
#[ignore = "requires isolated Core, explicit binary and a disposable sqa-switch-* HOME"]
fn resume_only_the_pending_candidate() -> Result<(), String> {
    let session = env::var("STOAT_HERDR_SESSION").unwrap();
    assert!(session.starts_with("sqa-switch-"));
    assert_eq!(env::var("HC_SESSION").unwrap(), session);
    let home = PathBuf::from(env::var_os("HOME").unwrap());
    assert!(home.ends_with(&session));
    for key in ["XDG_CONFIG_HOME", "XDG_STATE_HOME"] {
        assert!(PathBuf::from(env::var_os(key).unwrap()).starts_with(&home));
    }
    assert!(env::var_os("STOAT_HERDR_BIN").is_some());
    let fake = home.join("claude");
    assert!(!fake.exists());
    fs::write(
        &fake,
        r#"#!/usr/bin/python3
import os,sys,time
from pathlib import Path
root=Path(os.environ["HOME"])
with (root/"starts").open("a") as f: f.write("started\n")
if "--model" in sys.argv:
    (root/"pending").touch()
    while not (root/"ready").exists():
        time.sleep(0.02)
print("────────────\n❯\n────────────",flush=True)
while sys.stdin.readline():
    (root/"received").touch()
"#,
    )
    .unwrap();
    fs::set_permissions(&fake, fs::Permissions::from_mode(0o700)).unwrap();
    let client = Client::connect()?;
    assert!(client.list()?.terminals.is_empty());
    assert_eq!(client.agents(None)?, ["claude"]);
    let source = client.run(None, home.to_str(), Some("claude"), 80, 24)?;
    assert_eq!(source.argv.first(), Some(&fake.display().to_string()));
    wait(|| {
        client
            .read(&source.address, 0)
            .is_ok_and(|s| s.contains('❯'))
    });
    let switch = client.clone();
    let job = thread::spawn(move || switch.configure(&source, "fixture", ""));
    wait(|| home.join("pending").exists() || job.is_finished());
    if !home.join("pending").exists() {
        panic!("candidate was not started: {:?}", job.join());
    }
    client.disconnect();
    assert!(job.join().unwrap().is_err());
    let second = Client::connect()?;
    let (snapshot, waiting) = second.workspace(true)?;
    assert!(snapshot.terminals.is_empty());
    assert_eq!(waiting.len(), 1);
    fs::write(home.join("ready"), b"").unwrap();
    wait(|| second.read(&waiting[0], 0).is_ok_and(|s| s.contains('❯')));
    let (snapshot, unresolved) = second.workspace(false)?;
    assert!(unresolved.is_empty());
    assert_eq!(snapshot.terminals.len(), 1);
    assert_eq!(snapshot.terminals[0].address, waiting[0]);
    assert!(!home.join("received").exists());
    assert_eq!(
        fs::read_to_string(home.join("starts"))
            .unwrap()
            .lines()
            .count(),
        2
    );
    second.kill(&waiting[0])?;
    Ok(())
}
