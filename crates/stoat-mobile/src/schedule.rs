//! Drive the native timer from actual RPC work and deadlines. The wake hint
//! is not view state: even unchanged replies can move the next deadline.
use super::{Mobile, Worker};
use std::time::Instant;

impl Mobile {
    pub(super) fn link_wake(&self) -> Option<u64> {
        if self.suspended {
            return Some(0);
        }
        let now = Instant::now();
        let delay = |at: Instant| at.saturating_duration_since(now).as_millis().max(1) as u64;
        if let Some(at) = self.reconnect_at {
            return Some(delay(at));
        }
        if self.worker.as_ref().is_some_and(Worker::draining) {
            return Some(100);
        }
        let elapsed = now.saturating_duration_since(self.request_at).as_millis();
        match self.data.connection.as_str() {
            "offline" => return Some(0),
            "pairing" | "connecting" => {
                return Some(match elapsed {
                    0..=250 => 40,
                    251..=1500 => 110,
                    _ => 320,
                });
            }
            "connected" => (),
            _ => return None,
        }
        if self.mutation_pending || self.worker.as_ref().is_some_and(Worker::writing) {
            return Some(match elapsed {
                0..=120 => 24,
                121..=750 => 48,
                _ => 200,
            });
        }
        if self.refresh_pending || self.read_pending {
            return Some(match elapsed {
                0..=250 if self.idle_polls < 3 => 32,
                0..=1000 => 100,
                _ => 250,
            });
        }
        let list = self.next_list.max(self.input_until);
        let active = self
            .sessions
            .iter()
            .any(|p| p.id == self.data.active && p.online);
        Some(delay(if active {
            self.next_read.min(list)
        } else {
            list
        }))
    }
}
