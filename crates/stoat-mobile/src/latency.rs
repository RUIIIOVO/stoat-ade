#![cfg(any(target_os = "macos", target_os = "linux"))]
use crate::Mobile;
use serde_json::{Value, json};
use std::{
    thread,
    time::{Duration, Instant},
};
use stoat_link::desktop::Server;
fn step(phone: &mut Mobile, q: Value) -> Value {
    let v: Value = serde_json::from_str(&phone.call(&q.to_string())).unwrap();
    assert!(
        v["error"].as_str().unwrap_or_default().is_empty(),
        "unexpected mobile error"
    );
    v
}
fn until(phone: &mut Mobile, condition: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(18);
    loop {
        let v = step(phone, json!({"op":"poll"}));
        if condition(&v) {
            return v;
        }
        assert!(Instant::now() < deadline, "waiting for local fixture");
        let delay = phone.link_wake().unwrap_or(120);
        assert!(delay > 0, "active fixture lost its wakeup");
        thread::sleep(Duration::from_millis(delay));
    }
}
#[test]
#[ignore = "requires a fresh isolated sqa-phone-* Herdr session with STOAT_LINK_LOOPBACK=1"]
fn terminal_echo_with_delayed_rpc() {
    measure(Mode::Delayed);
}

#[test]
#[ignore = "one minute, requires a fresh isolated sqa-phone-* Herdr session with STOAT_LINK_LOOPBACK=1"]
fn terminal_idle_then_write() {
    measure(Mode::Idle);
}

#[test]
#[ignore = "requires previously authorized ephemeral loopback-only relay credentials"]
fn private_relay_echo() {
    measure(Mode::Private);
}

enum Mode {
    Delayed,
    Private,
    Idle,
}

fn measure(mode: Mode) {
    let private = matches!(mode, Mode::Private);
    let session = std::env::var("STOAT_HERDR_SESSION").unwrap();
    assert!(session.starts_with("sqa-phone-"));
    for key in ["XDG_CONFIG_HOME", "XDG_STATE_HOME", "STOAT_DATA_DIR"] {
        assert!(std::env::var(key).unwrap().contains(&session));
    }
    assert_eq!(std::env::var("STOAT_LINK_LOOPBACK").unwrap(), "1");
    let client = stoat_herdr::Client::connect().unwrap();
    assert!(client.list().unwrap().terminals.is_empty());
    let server = Server::loopback();
    if private {
        let profile = std::env::var("STOAT_QA_DESKTOP").unwrap();
        server.import_relay(std::path::Path::new(&profile)).unwrap();
        server.start_custom().unwrap();
    } else {
        server.start(false).unwrap();
    }
    server.invite().unwrap();
    let dir = std::env::var("STOAT_DATA_DIR").unwrap();
    let mut phone = Mobile::new(dir.clone().into(), "Test");
    if private {
        let config = std::fs::read_to_string(std::env::var("STOAT_QA_MOBILE").unwrap()).unwrap();
        step(&mut phone, json!({"op":"import_relay","config":config}));
    } else if matches!(mode, Mode::Delayed) {
        phone.one_way = Duration::from_millis(150);
    }
    let invitation = server.view().code.unwrap();
    step(&mut phone, json!({"op":"pair","code":invitation}));
    if private {
        step(&mut phone, json!({"op":"confirm_relay"}));
    }
    until(&mut phone, |_| server.view().pending.is_some());
    let peer = server.view().pending.unwrap().id;
    let approve = Instant::now();
    server.approve(&peer).unwrap();
    let authorized = until(&mut phone, |v| v["connection"] == "connected");
    if private {
        assert_eq!(authorized["link"]["path"], "relay");
        assert_eq!(authorized["link"]["node"], "private");
        // The dial can already be using a relay while home selection is
        // still finishing its independent measurements.
        assert!(matches!(
            authorized["relay_status"]["state"].as_str(),
            Some("connecting" | "ready")
        ));
    } else {
        assert_eq!(authorized["link"]["path"], "direct");
        assert_eq!(authorized["relay_status"]["state"], "disabled");
    }
    let connected = approve.elapsed();
    until(&mut phone, |v| {
        v["connection"] == "connected" && !v["hosts"].as_array().unwrap().is_empty()
    });
    let hosts = approve.elapsed();
    let start = Instant::now();
    step(&mut phone, json!({"op":"open","kind":"terminal","cwd":dir}));
    let ready = until(&mut phone, |v| {
        v["terminal_ready"] == true && !v["screen"].as_str().unwrap().is_empty()
    });
    println!(
        "approved to connected {connected:?}, hosts {hosts:?}, launch to first frame {:?}",
        start.elapsed()
    );
    let id = ready["active"].as_str().unwrap();
    let addr = client.list().unwrap().terminals[0].address.clone();
    let metrics = phone.worker.as_ref().unwrap().samples.clone();
    if matches!(mode, Mode::Idle) {
        let settle = Instant::now() + Duration::from_secs(20);
        while phone.idle_polls < 9 {
            assert!(Instant::now() < settle, "terminal did not settle");
            thread::sleep(Duration::from_millis(phone.link_wake().unwrap()));
            step(&mut phone, json!({"op":"poll"}));
        }
        metrics.lock().unwrap().clear();
        let end = Instant::now() + Duration::from_secs(60);
        let mut wakes = 0;
        let mut snapshots = 0;
        loop {
            let remaining = end.saturating_duration_since(Instant::now());
            let delay = Duration::from_millis(phone.data.link_wake_ms.unwrap());
            assert!(!delay.is_zero());
            thread::sleep(delay.min(remaining));
            if Instant::now() >= end {
                break;
            }
            let revision = phone.data.revision;
            let response = step(&mut phone, json!({"op":"poll","if_revision":revision}));
            wakes += 1;
            if response["unchanged"] != true {
                snapshots += 1;
            }
        }
        let calls = metrics.lock().unwrap().len();
        println!("60s idle: bridge wakes={wakes}, full snapshots={snapshots}, RPC={calls}");
        assert!(wakes > 0 && calls > 0);
        let start = Instant::now();
        step(
            &mut phone,
            json!({"op":"write","expected":id,"text":"printf 'awake-%d\\n' 1234\r"}),
        );
        until(&mut phone, |v| {
            v["screen"].as_str().unwrap().contains("awake-1234")
        });
        println!("echo after idle {:?}", start.elapsed());
        assert_eq!(
            client
                .read(&addr, 128)
                .unwrap()
                .matches("awake-1234")
                .count(),
            1
        );
        client.kill(&addr).unwrap();
        server.stop().unwrap();
        return;
    }
    let n = if private { 8 } else { 12 };
    for burst in [false, true] {
        let mut samples = Vec::new();
        for idx in 0..n {
            let index = if burst { 111 + idx } else { 211 + idx };
            let marker = format!("terminal-{index}");
            let input = format!("printf 'terminal-%d\\n' {index}");
            phone
                .worker
                .as_ref()
                .unwrap()
                .marker
                .store(index, std::sync::atomic::Ordering::Release);
            metrics.lock().unwrap().clear();
            if burst {
                for text in input.as_bytes().chunks(3) {
                    let text = std::str::from_utf8(text).unwrap();
                    step(&mut phone, json!({"op":"write","expected":id,"text":text}));
                    thread::sleep(Duration::from_millis(65));
                }
            }
            let submitted = if burst {
                "\r".to_string()
            } else {
                format!("{input}\r")
            };
            let start = Instant::now();
            step(
                &mut phone,
                json!({"op":"write","expected":id,"text":submitted}),
            );
            until(&mut phone, |v| {
                v["screen"].as_str().unwrap().contains(&marker)
            });
            let observed = Instant::now();
            let elapsed = observed.duration_since(start).as_millis();
            let trace = metrics.lock().unwrap();
            let last = trace.iter().rfind(|x| x.enter).unwrap();
            let queue = last.start.duration_since(start).as_millis();
            let roundtrip = last.end.duration_since(last.start).as_millis();
            let remaining = observed.duration_since(last.end).as_millis();
            let count = |name| {
                trace
                    .iter()
                    .filter(|x| x.op == name && x.end > start)
                    .count()
            };
            println!(
                "burst={burst} total={elapsed} queue={queue} write={roundtrip} after={remaining} echoed={} Poll={} List={} Screen={}",
                last.echoed,
                count("Poll"),
                count("List"),
                count("Screen")
            );
            drop(trace);
            assert_eq!(
                client.read(&addr, 128).unwrap().matches(&marker).count(),
                1,
                "duplicate shell execution"
            );
            samples.push(elapsed);
        }
        samples.sort_unstable();
        println!(
            "private={private} burst={burst} N={n} adaptive UI polls: median {} p90 {} max {} ms",
            (samples[n / 2 - 1] + samples[n / 2]) / 2,
            samples[(n * 9).div_ceil(10) - 1],
            samples[n - 1]
        );
    }
    if private {
        let connected = until(&mut phone, |v| v["relay_status"]["state"] == "ready");
        assert_eq!(connected["relay_status"]["node"], "private");
        assert_eq!(connected["link"]["node"], "private");
        assert!(connected["link"]["rtt_ms"].as_u64().is_some());
    }
    if !private {
        // The command completes after the first-frame grace interval. An empty
        // acknowledgement is not evidence of delivery failure.
        step(
            &mut phone,
            json!({"op":"write","expected":id,"text":"sleep 0.65; printf 'delayed-%d\\n' 543\r"}),
        );
        until(&mut phone, |v| {
            v["screen"].as_str().unwrap().contains("delayed-543")
        });
        assert_eq!(
            client
                .read(&addr, 128)
                .unwrap()
                .matches("delayed-543")
                .count(),
            1
        );
    }
    client.kill(&addr).unwrap();
    server.stop().unwrap();
}
