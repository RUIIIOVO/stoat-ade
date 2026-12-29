//! A token rotation must not replace the last working credential until
//! both the original desktop and this phone's protected store accept it.
use super::{Mobile, Reply, Start};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use stoat_link::Client;
use zeroize::Zeroizing;

pub(super) struct Pending {
    previous: String,
    save: Option<(u64, Reply)>,
}

impl Mobile {
    pub(super) fn relay_expired(&self) -> bool {
        self.relay_expiry.is_some_and(|deadline| {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs()
                >= deadline
        })
    }

    pub(super) fn renew_relay(&mut self, config: Zeroizing<String>) {
        if self.secret.is_empty()
            || self.worker.is_some()
            || self.suspended
            || !matches!(
                self.data.connection.as_str(),
                "offline" | "relay_expired" | "unavailable"
            )
        {
            self.error(
                "请先断开连接，再更新自定义中继。",
                "Disconnect before updating a private relay.",
            );
            return;
        }
        let credential = match Client::renew_private_relay(&self.secret, &config) {
            Ok(candidate) => candidate,
            Err(err) if err.starts_with("expired:") => {
                self.error("新中继配置已过期。", "The new relay profile has expired.");
                return;
            }
            Err(_) => {
                self.error(
                    "请使用原中继地址、新令牌和有效证书。",
                    "Use the same relay address, a new token and a valid certificate.",
                );
                return;
            }
        };
        let previous = self.data.connection.clone();
        self.start(Start::Restore(credential));
        self.renewal = Some(Pending {
            previous,
            save: None,
        });
    }

    pub(super) fn cancel_renewal(&mut self) {
        let Some(pending) = self.renewal.as_mut() else {
            return;
        };
        self.data.connection = std::mem::take(&mut pending.previous);
        self.stop_worker();
        self.changed();
    }

    pub(super) fn relay_saved(&mut self, id: u64, success: bool) {
        let Some(pending) = self.renewal.as_mut() else {
            return;
        };
        if !matches!(pending.save, Some((stamp, _)) if stamp == id) {
            return;
        }
        if !success {
            self.cancel_renewal();
            self.error(
                "未能安全保存新令牌，原配对已保留。",
                "Couldn't save the new token securely. Your previous pairing was kept.",
            );
            return;
        }
        let Some((_, reply)) = pending.save.take() else {
            return;
        };
        self.renewal = None;
        self.accept_open(reply, false);
    }

    pub(super) fn opened(&mut self, reply: Reply) {
        if let Some(pending) = self.renewal.as_mut() {
            let Reply::Open { secret, .. } = &reply else {
                return;
            };
            // A welcome can sit in the queue during a background transition.
            // An expired candidate may not replace the previous secure item.
            let valid = Client::private_relay(secret).is_ok_and(|profile| {
                profile.is_some_and(|(url, expiry)| {
                    url == self.data.relay_url
                        && expiry.is_none_or(|at| {
                            SystemTime::now()
                                .duration_since(UNIX_EPOCH)
                                .unwrap_or_default()
                                .as_secs()
                                < at
                        })
                })
            });
            if !valid {
                self.failed("expired");
                return;
            }
            let stamp = self.data.revision.wrapping_add(1);
            self.data.secret.clone_from(secret);
            self.data.relay_save = Some(stamp);
            pending.save = Some((stamp, reply));
            self.changed();
        } else {
            self.accept_open(reply, self.secret.is_empty());
        }
    }

    fn accept_open(&mut self, reply: Reply, write_new: bool) {
        let Reply::Open {
            computer,
            secret,
            relay_url,
            scope,
            monitor,
        } = reply
        else {
            return;
        };
        self.monitor = monitor;
        self.next_observation = Instant::now();
        self.relay_expiry = Client::private_relay(&secret)
            .ok()
            .flatten()
            .and_then(|(_, expires)| expires);
        self.data.relay_url = relay_url;
        self.data.relay_target.clear();
        self.relay_config = None;
        let changed = self.local.bind(&scope, &[&self.secret, &secret]);
        if write_new {
            self.data.secret.clone_from(&secret);
        }
        self.secret = secret;
        self.data.computer = computer;
        self.data.verification.clear();
        self.data.connection = "connected".into();
        self.idle_polls = 0;
        self.next_list = Instant::now();
        self.next_read = Instant::now();
        self.input_until = Instant::now();
        if changed { self.save() } else { self.changed() }
    }
}
