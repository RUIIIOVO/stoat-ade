//! Drive the native timer from actual RPC work and deadlines. The wake hint
//! is not view state: even unchanged replies can move the next deadline.
use super::{Mobile, Worker};
use std::time::{Duration, Instant};

impl Mobile {
    pub(super) fn link_wake(&self) -> Option<u64> {
        if self.suspended {
            return Some(0);
        }
        let now = Instant::now();
        let delay = |at: Instant| at.saturating_duration_since(now).as_millis().max(1) as u64;
        // A retired worker may still acknowledge the last send. Drain its
        // local channel even after manual disconnect, without redialling.
        if self.awaiting_receipt() && self.worker.is_none() {
            return Some(self.reconnect_at.map_or(250, |at| delay(at).min(250)));
        }
        if let Some(at) = self.reconnect_at {
            return Some(delay(at));
        }
        if self.worker.as_ref().is_some_and(Worker::draining) {
            return Some(100);
        }
        let elapsed = now.saturating_duration_since(self.request_at).as_millis();
        match self.data.connection.as_str() {
            "offline" | "relay_expired" | "unavailable" => return Some(0),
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

    /// Observe using existing UI wakes only. Reading QUIC statistics on every
    /// keystroke or changing a large terminal snapshot on every ACK is wasteful.
    pub(super) fn observe_link(&mut self) {
        let now = Instant::now();
        let (link, relay) = if self.suspended {
            Default::default()
        } else if self.data.connection == "connected" {
            if now < self.next_observation {
                return;
            }
            self.next_observation = now + Duration::from_secs(2);
            self.monitor.status()
        } else if self.data.connection == "connecting" {
            (
                stoat_link::LinkStatus {
                    path: stoat_link::LinkPath::Reconnecting,
                    ..Default::default()
                },
                Default::default(),
            )
        } else {
            Default::default()
        };
        if link != self.data.link || relay != self.data.relay_status {
            self.data.link = link;
            self.data.relay_status = relay;
            self.changed();
        }
    }

    /// OS network notifications are hints, never an instruction to reconnect
    /// a manually disconnected device, re-pair or repeat the last request.
    pub(super) fn network_change(&mut self) {
        if self.suspended {
            return;
        }
        let now = Instant::now();
        if self.data.connection == "connected" {
            self.monitor.network_change();
            self.next_observation = now;
        } else if let Some(at) = self.reconnect_at.as_mut() {
            // Coalesce bursts without bypassing the relay's own permit limits.
            let next = (*at).min(now + Duration::from_secs(1));
            if next != *at {
                *at = next;
                self.changed();
            }
        }
    }
}
