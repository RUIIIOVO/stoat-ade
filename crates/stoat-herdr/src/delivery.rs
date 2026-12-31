//! Core can wait for an editor to settle for several seconds. Reserve only
//! that terminal during delivery so snapshots and other chats remain usable.
use super::{Client, Terminal, configure};
use std::{
    collections::HashSet,
    sync::{LazyLock, Mutex},
};

#[derive(Clone, Hash, Eq, PartialEq)]
struct Key(String, String, u64);
static ACTIVE: LazyLock<Mutex<HashSet<Key>>> = LazyLock::new(Default::default);
pub(super) struct Delivery(Key);

impl Drop for Delivery {
    fn drop(&mut self) {
        ACTIVE.lock().unwrap().remove(&self.0);
    }
}
impl Client {
    fn delivery_key(&self, t: &Terminal) -> Key {
        Key(self.session.clone(), t.address.clone(), t.created_ms)
    }

    pub(super) fn begin_delivery(&self, t: &Terminal) -> Result<Delivery, String> {
        let _switch = configure::SWITCH.lock().unwrap();
        let key = self.delivery_key(t);
        if !ACTIVE.lock().unwrap().insert(key.clone()) {
            return Err("blocked: delivery already in progress".into());
        }
        Ok(Delivery(key))
    }

    // Recheck while holding SWITCH immediately before closing/replacing.
    pub(super) fn delivering(&self, t: &Terminal) -> bool {
        ACTIVE.lock().unwrap().contains(&self.delivery_key(t))
    }
}

pub(super) fn startup_refusal(error: &str, terminal: &str) -> bool {
    error.strip_prefix(terminal).is_some_and(|s| {
        s.starts_with(" is still starting: its output has not settled nothing was typed;")
    })
}

#[test]
fn never_retry_an_uncertain_send() {
    assert!(startup_refusal(
        "t1 is still starting: its output has not settled nothing was typed; check hc read t1, then retry",
        "t1"
    ));
    assert!(!startup_refusal(
        "t1 is still starting: its output has not settled",
        "t1"
    ));
    assert!(!startup_refusal(
        "Herdr terminal.send timed out. Check the session before retrying.",
        "t1"
    ));
}
